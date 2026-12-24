//! Voxel Volumes drawn on a real GPU, offscreen. Each test skips itself
//! (with a note) on machines without a usable Vulkan device.

use std::sync::Arc;

use voxear_core::math::{Quat, Vec3};
use voxear_ecs::World;
use voxear_render::{
    AmbientOcclusion, AntiAliasing, AntiAliasingMode, BoxBone, BoxModel, Camera, Light, MaterialDesc, MeshRenderer,
    ModelBox, OutputId, PostProcess, Primitive, Renderer, RendererSettings, Sky, VoxelArea, VoxelAreaRules, VoxelBiomes,
    VoxelCover, VoxelCoverKind, VoxelEdit, VoxelGenerator, VoxelGround, VoxelMaterial, VoxelPrint, VoxelPrintMaterial,
    VoxelPrintSettings, VoxelStamp, VoxelTrees, VoxelVolume, Voxels, WindZone,
};
use voxear_render::{GlobalIllumination, Ocean, VoxelEdits, Weather};
use voxear_scene::Transform;
use voxear_terrain::blocks::plant::{PlantDef, PlantKind};
use voxear_terrain::generate::{
    Cells, Graph, Landmass, OwnVoxels, Preset, WorldGen,
    nodes::{NodeKind, Output, Rivers},
    starters,
};

const WIDTH: u32 = 640;
const HEIGHT: u32 = 360;

fn renderer() -> Option<Renderer> {
    match Renderer::new_offscreen(WIDTH, HEIGHT, &RendererSettings::default()) {
        Ok(renderer) => Some(renderer),
        Err(error) => {
            eprintln!("skipping: no usable GPU ({error:#})");
            None
        }
    }
}

/// Renders until every volume is made, then `frames` more.
fn render(renderer: &mut Renderer, world: &World, frames: u32) -> Vec<u8> {
    let mut time = 0.0;
    let started = std::time::Instant::now();
    loop {
        time += 1.0 / 60.0;
        renderer.render(world, time).expect("frame renders");
        if !renderer.voxel_volumes_making() {
            break;
        }
        assert!(started.elapsed().as_secs() < 60, "the volume is made within a minute");
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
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
/// above `(8, ·, 8)`: +x to the right, +z up the screen.
fn from_above(height: f32, x: f32, z: f32) -> (u32, u32) {
    let half = (30f32).to_radians().tan() * height;
    let u = (x - 8.0) / (half * WIDTH as f32 / HEIGHT as f32);
    let v = (z - 8.0) / half;
    (((u + 1.0) * 0.5 * WIDTH as f32) as u32, ((1.0 - v) * 0.5 * HEIGHT as f32) as u32)
}

/// A red pillar of cubes, 1/8 m each, a metre square and three metres tall.
fn pillar() -> BoxModel {
    let mut model = BoxModel { pixels_per_block: 8.0, ..BoxModel::default() };
    let mut bone = BoxBone::new("root", None, Vec3::ZERO);
    bone.boxes.push(ModelBox {
        voxels: Some(Voxels::filled([8, 24, 8], 1)),
        ..ModelBox::new(Vec3::new(-4.0, 0.0, -4.0), [8, 24, 8], [0, 0])
    });
    model.bones.push(bone);
    model.palette.push([220, 30, 30, 255]);
    model
}

/// A volume 16 m square with flat bare ground a metre up and the pillar in
/// its middle, seen straight down from 20 m over the ground, the sun low in
/// the west.
fn field(ambient_occlusion: bool) -> World {
    let mut world = World::new();
    let ground = VoxelGround { height: 1.0, hills: 0.0, grass: 0.0, flowers: 0.0, ..VoxelGround::default() };
    let volume = VoxelVolume {
        size: Vec3::new(16.0, 6.0, 16.0),
        ground: Some(ground),
        stamps: vec![VoxelStamp { model: Arc::new(pillar()), at: Vec3::new(8.0, 1.0, 8.0), turn: 0.0, scale: 1.0 }],
        ..VoxelVolume::default()
    };
    world.spawn((volume, Transform::default()));
    let down = Quat::from_rotation_x(std::f32::consts::FRAC_PI_2);
    world.spawn((Camera::default(), Transform::new(Vec3::new(8.0, 21.0, 8.0), down, Vec3::ONE)));
    let towards_sun = Vec3::new(-35f32.to_radians().cos(), 35f32.to_radians().sin(), 0.0);
    let sun = Quat::from_rotation_arc(Vec3::Z, -towards_sun);
    world.spawn((Light::directional(Vec3::ONE, 3.0), Transform::new(Vec3::ZERO, sun, Vec3::ONE)));
    world.insert_resource(Sky { ambient: 0.3, ..Sky::default() });
    let anti_aliasing = AntiAliasing { mode: AntiAliasingMode::Off, ..AntiAliasing::default() };
    let ao = AmbientOcclusion { enabled: ambient_occlusion, ..AmbientOcclusion::default() };
    world.insert_resource(PostProcess { anti_aliasing, ambient_occlusion: ao, ..PostProcess::neutral() });
    world
}

fn check_field(pixels: &[u8]) {
    let at = |x: f32, z: f32| {
        let (px, py) = from_above(20.0, x, z);
        rgb_at(pixels, px, py)
    };
    // The ground's top, lit: green.
    let [r, g, b] = at(3.0, 12.0);
    assert!(g > r && g > b && g > 50, "the ground: {r} {g} {b}");
    // The pillar's top: red.
    let [r, g, b] = at(8.0, 8.0);
    assert!(r > g * 2 && r > b * 2 && r > 60, "the pillar's top: {r} {g} {b}");
    // East of the pillar, in its traced shadow, darker than open ground the same distance west.
    let brightness = |x: f32, z: f32| at(x, z).iter().sum::<i32>();
    let (open, shadowed) = (brightness(4.0, 8.0), brightness(11.5, 8.0));
    assert!(shadowed * 3 < open * 2, "east of the pillar in its shadow: {shadowed} against {open}");
    // Off the volume: the sky, not green.
    let (px, py) = from_above(20.0, -6.0, 8.0);
    let [r, g, b] = rgb_at(pixels, px.min(WIDTH - 1), py);
    assert!(!(g > r + 20 && g > b + 20), "off the volume is not ground: {r} {g} {b}");
}

#[test]
fn a_volumes_ground_and_a_stamped_model_are_drawn_lit_and_the_model_shadows_the_ground() {
    let Some(mut renderer) = renderer() else { return };
    let world = field(false);
    let pixels = render(&mut renderer, &world, 4);
    keep_image("voxel field.png", &pixels);
    check_field(&pixels);
    let counts = renderer.stats().voxels;
    assert_eq!(counts.volumes, 1);
    assert!(counts.bricks > 0 && counts.bytes > 0, "{counts:?}");
}

#[test]
fn a_volume_is_drawn_the_same_through_the_depth_pass_with_ambient_occlusion_on() {
    let Some(mut renderer) = renderer() else { return };
    let world = field(true);
    let pixels = render(&mut renderer, &world, 4);
    keep_image("voxel field with ao.png", &pixels);
    check_field(&pixels);
}

#[test]
fn a_volumes_voxels_shadow_a_model_standing_by_them() {
    let Some(mut renderer) = renderer() else { return };
    let mut world = field(true);
    // A white slab of a model 4 m square on the ground east of the pillar, across its shadow.
    let cube = renderer.primitive(Primitive::Cube).unwrap();
    let white = MaterialDesc { base_color: [0.8, 0.8, 0.8, 1.0], roughness: 0.9, ..MaterialDesc::default() };
    let white = renderer.add_material(&white).unwrap();
    let slab = Transform::new(Vec3::new(12.0, 1.1, 8.0), Quat::IDENTITY, Vec3::new(4.0, 0.2, 4.0));
    world.spawn((MeshRenderer::new(cube, white), slab));
    let pixels = render(&mut renderer, &world, 4);
    keep_image("voxel shadow on a model.png", &pixels);
    let brightness = |x: f32, z: f32| {
        let (px, py) = from_above(20.0, x, z);
        rgb_at(&pixels, px, py).iter().sum::<i32>()
    };
    // On the slab, in the pillar's shadow along its middle, and lit either side of it.
    let shadowed = brightness(11.0, 8.0);
    for open in [brightness(11.0, 6.6), brightness(11.0, 9.4)] {
        assert!(shadowed * 3 < open * 2, "the pillar's shadow on the slab: {shadowed} against {open}");
    }
}

/// A white slab of a model 4 m square east of the field's pillar, across
/// where its shadow falls, in `world`.
fn slab(renderer: &mut Renderer, world: &mut World) {
    let cube = renderer.primitive(Primitive::Cube).unwrap();
    let white = MaterialDesc { base_color: [0.8, 0.8, 0.8, 1.0], roughness: 0.9, ..MaterialDesc::default() };
    let white = renderer.add_material(&white).unwrap();
    let slab = Transform::new(Vec3::new(12.0, 1.1, 8.0), Quat::IDENTITY, Vec3::new(4.0, 0.2, 4.0));
    world.spawn((MeshRenderer::new(cube, white), slab));
}

/// The field's camera, sun and sky with no volume.
fn field_with_no_volume() -> World {
    let mut world = field(false);
    let volume = world.query_ref::<(voxear_ecs::Entity, &VoxelVolume)>().into_iter().next().unwrap().0;
    world.despawn(volume);
    world
}

#[test]
fn a_level_with_no_volume_after_one_with_a_volume_keeps_none_of_its_shadows() {
    let Some(mut renderer) = renderer() else { return };
    let mut world = field(false);
    slab(&mut renderer, &mut world);
    let pixels = render(&mut renderer, &world, 4);
    keep_image("voxel level before the switch.png", &pixels);
    let brightness = |pixels: &[u8], x: f32, z: f32| {
        let (px, py) = from_above(20.0, x, z);
        rgb_at(pixels, px, py).iter().sum::<i32>()
    };
    let (shadowed, open) = (brightness(&pixels, 11.0, 8.0), brightness(&pixels, 11.0, 6.6));
    assert!(shadowed * 3 < open * 2, "the pillar's shadow on the slab first: {shadowed} against {open}");
    // The next level: the same slab, sun and camera, and no volume, as the editor opening another level does.
    let mut next = field_with_no_volume();
    slab(&mut renderer, &mut next);
    let pixels = render(&mut renderer, &next, 4);
    keep_image("voxel level after the switch.png", &pixels);
    // Lit the same where the pillar's shadow fell as beside it, and as a renderer that never drew the volume.
    let (where_shadow_was, open) = (brightness(&pixels, 11.0, 8.0), brightness(&pixels, 11.0, 6.6));
    assert!((where_shadow_was - open).abs() * 10 < open, "no shadow left: {where_shadow_was} against {open}");
    let mut fresh = crate::renderer().expect("a second renderer on the same GPU");
    let mut alone = field_with_no_volume();
    slab(&mut fresh, &mut alone);
    let reference = render(&mut fresh, &alone, 4);
    keep_image("voxel level never drawn.png", &reference);
    let (x0, y0) = from_above(20.0, 10.2, 9.8);
    let (x1, y1) = from_above(20.0, 13.8, 6.2);
    let mut worst = 0;
    for y in y0..y1 {
        for x in x0..x1 {
            let [a, b] = [rgb_at(&pixels, x, y), rgb_at(&reference, x, y)];
            worst = worst.max((0..3).map(|i| (a[i] - b[i]).abs()).max().unwrap());
        }
    }
    assert!(worst <= 8, "the slab as a renderer that never drew a volume draws it, at worst {worst} apart");
    assert_eq!(renderer.stats().voxels.volumes, 0);
}

/// A sun shining from `towards_sun` at `intensity`, a plain sky and no
/// anti-aliasing, in `world`.
fn sun_and_sky(world: &mut World, towards_sun: Vec3, intensity: f32) {
    let sun = Quat::from_rotation_arc(Vec3::Z, -towards_sun.normalize());
    world.spawn((Light::directional(Vec3::ONE, intensity), Transform::new(Vec3::ZERO, sun, Vec3::ONE)));
    world.insert_resource(Sky { ambient: 0.3, ..Sky::default() });
    let anti_aliasing = AntiAliasing { mode: AntiAliasingMode::Off, ..AntiAliasing::default() };
    world.insert_resource(PostProcess { anti_aliasing, ..PostProcess::neutral() });
}

/// How far off the near and the far pond are, and how high over the ground
/// and how far down the camera looks over them.
const PONDS: [f32; 2] = [12.0, 90.0];
const POND_EYE: f32 = 8.0;
const POND_PITCH: f32 = 15.0;

/// Bare plains with two pits 3 m wide and 12 m long dug about `PONDS` metres
/// south of a camera looking south down along them, each down to the foot of the brick
/// its rim's lowest voxel is in, that four voxels up it; and where each is.
fn pond_pits() -> (World, [Vec3; 2]) {
    let world = Arc::new(without_rivers(&starter("Battlefield Plains")));
    let (x, z) = (8.0, 100.0);
    let mut scene = generated_view(world, x, z, POND_EYE, POND_PITCH);
    let mut pits = [Vec3::ZERO; 2];
    for volume in scene.query::<&mut VoxelVolume>() {
        volume.ground = Some(VoxelGround { grass: 0.0, flowers: 0.0, ..VoxelGround::default() });
        // Both in full detail, as the water poured is.
        volume.reach = 128.0;
        for (i, away) in PONDS.into_iter().enumerate() {
            let rim = |z: f32| {
                let corners = [(-1.5, -6.0), (1.5, -6.0), (-1.5, 6.0), (1.5, 6.0), (-1.5, 0.0), (1.5, 0.0)];
                let low = corners.map(|(dx, dz)| voxear_render::voxel_ground_at(volume, x + dx, z + dz).unwrap().0);
                (low.into_iter().fold(f32::MAX, f32::min) * 16.0).floor() as i32 - 1
            };
            let pz = (0..160)
                .map(|k| z + away + k as f32 * 0.25)
                .find(|&pz| rim(pz).rem_euclid(8) == 4)
                .expect("a place for the pond");
            let top = rim(pz);
            pits[i] = Vec3::new(x, (top - top.rem_euclid(8) + 1) as f32 / 16.0, pz);
            let pit = VoxelEdit::boxed(pits[i], Vec3::new(3.0, 1.0, 12.0), Quat::IDENTITY, None);
            volume.edits.push(pit.clone());
            voxear_render::voxel_water_after_edit(volume, &pit);
        }
    }
    (scene, pits)
}

#[test]
fn water_of_voxels_far_off_is_lit_by_the_sun_as_it_is_near() {
    let Some(mut renderer) = renderer() else { return };
    let (mut scene, pits) = pond_pits();
    render(&mut renderer, &scene, 1);
    let mut tops = [0.0; 2];
    for volume in scene.query::<&mut VoxelVolume>() {
        for (i, pit) in pits.into_iter().enumerate() {
            let poured = voxear_render::voxel_pour(volume, &[(pit * 16.0).floor().as_ivec3()], None);
            assert!(poured.voxels >= 48 * 48, "the pond {} m off is filled: {poured:?}", PONDS[i]);
            tops[i] = poured.level.unwrap();
        }
    }
    let lit = render(&mut renderer, &scene, 4);
    keep_image("water far and near.png", &lit);
    for light in scene.query::<&mut Light>() {
        light.intensity = 0.0;
    }
    let unlit = render(&mut renderer, &scene, 4);
    // What the sun adds to the middle of each pond. Where its pixels are wider than a group of voxels, then a brick,
    // the walk towards the sun from the water goes a group or a brick at a time: started on the water, it once met
    // its own group or brick, the water and the bed in it, and the pond was in its own shadow from a straight line
    // across it.
    let eye = scene.query_ref::<(&Camera, &Transform)>().into_iter().next().unwrap().1.position;
    let sun_on = |i: usize| {
        let below = ((eye.y - tops[i]) / (pits[i].z - eye.z)).atan() - POND_PITCH.to_radians();
        let y = (HEIGHT as f32 * 0.5 * (1.0 + below.tan() / 30f32.to_radians().tan())) as u32;
        let [r, g, b] = rgb_at(&lit, WIDTH / 2, y);
        assert!(g < b + 30 && g < r + 30, "water, not grass, {} m off at row {y}: {r} {g} {b}", pits[i].z - eye.z);
        let added = |x: u32| (0..3).map(|c| rgb_at(&lit, x, y)[c] - rgb_at(&unlit, x, y)[c]).sum::<i32>();
        (WIDTH / 2 - 4..WIDTH / 2 + 4).map(added).sum::<i32>()
    };
    let (near, far) = (sun_on(0), sun_on(1));
    assert!(near > 200, "the sun lights the near pond: {near}");
    assert!(far * 2 > near, "the sun lights the far pond as the near: {far} against {near}");
}

/// Bare ground 16 m square with a slab of cubes 6 m square and a metre
/// thick 99 m over it, the sun straight overhead, seen straight down from
/// 20 m over the ground.
fn under_a_high_slab() -> World {
    let mut world = World::new();
    let ground = VoxelGround { height: 1.0, hills: 0.0, grass: 0.0, flowers: 0.0, ..VoxelGround::default() };
    let mut slab = BoxModel { pixels_per_block: 8.0, ..BoxModel::default() };
    let mut bone = BoxBone::new("root", None, Vec3::ZERO);
    bone.boxes.push(ModelBox {
        voxels: Some(Voxels::filled([48, 8, 48], 1)),
        ..ModelBox::new(Vec3::new(-24.0, 0.0, -24.0), [48, 8, 48], [0, 0])
    });
    slab.bones.push(bone);
    slab.palette.push([120, 120, 120, 255]);
    let volume = VoxelVolume {
        size: Vec3::new(16.0, 104.0, 16.0),
        ground: Some(ground),
        stamps: vec![VoxelStamp { model: Arc::new(slab), at: Vec3::new(8.0, 100.0, 8.0), turn: 0.0, scale: 1.0 }],
        ..VoxelVolume::default()
    };
    world.spawn((volume, Transform::default()));
    let down = Quat::from_rotation_x(std::f32::consts::FRAC_PI_2);
    world.spawn((Camera::default(), Transform::new(Vec3::new(8.0, 21.0, 8.0), down, Vec3::ONE)));
    sun_and_sky(&mut world, Vec3::new(0.0, 1.0, 0.001), 3.0);
    world
}

#[test]
fn a_voxels_shadow_reaches_the_ground_from_high_over_it() {
    let Some(mut renderer) = renderer() else { return };
    let pixels = render(&mut renderer, &under_a_high_slab(), 4);
    keep_image("voxel shadow from high.png", &pixels);
    let brightness = |x: f32, z: f32| {
        let (px, py) = from_above(20.0, x, z);
        rgb_at(&pixels, px, py).iter().sum::<i32>()
    };
    // Under the slab, as far up as a tall tree's crown, and in the open beside it.
    let (shadowed, open) = (brightness(8.0, 8.0), brightness(2.0, 14.0));
    assert!(shadowed * 3 < open * 2, "the high slab's shadow on the ground: {shadowed} against {open}");
}

#[test]
fn a_volume_changed_is_made_again_and_one_taken_away_is_drawn_no_more() {
    let Some(mut renderer) = renderer() else { return };
    let mut world = field(false);
    render(&mut renderer, &world, 1);
    let entity = world.query_ref::<(voxear_ecs::Entity, &VoxelVolume)>().into_iter().next().unwrap().0;
    // The pillar moved west: its top now red where the ground was.
    world.get_mut::<VoxelVolume>(entity).unwrap().stamps[0].at = Vec3::new(4.0, 1.0, 8.0);
    let pixels = render(&mut renderer, &world, 2);
    let (px, py) = from_above(20.0, 4.0, 8.0);
    let [r, g, _] = rgb_at(&pixels, px, py);
    assert!(r > g * 2, "the pillar moved: {r} {g}");
    world.remove::<VoxelVolume>(entity);
    let pixels = render(&mut renderer, &world, 2);
    let (px, py) = from_above(20.0, 3.0, 12.0);
    let [r, g, b] = rgb_at(&pixels, px, py);
    assert!(!(g > r + 20 && g > b + 20), "the volume is gone: {r} {g} {b}");
    assert_eq!(renderer.stats().voxels.volumes, 0);
}

#[test]
fn a_volume_in_another_dimension_is_drawn_only_where_the_camera_sees_that_dimension() {
    use voxear_scene::{DimensionId, InDimension};
    let Some(mut renderer) = renderer() else { return };
    let mut world = field(false);
    let volume = world.query_ref::<(voxear_ecs::Entity, &VoxelVolume)>().into_iter().next().unwrap().0;
    let camera = world.query_ref::<(voxear_ecs::Entity, &Camera)>().into_iter().next().unwrap().0;
    // The volume in a dimension of its own, the camera in the level's: nothing of it shows.
    world.insert(volume, InDimension(DimensionId(1)));
    let pixels = render(&mut renderer, &world, 3);
    keep_image("voxel field in another dimension.png", &pixels);
    let (px, py) = from_above(20.0, 3.0, 12.0);
    let [r, g, b] = rgb_at(&pixels, px, py);
    assert!(!(g > r + 20 && g > b + 20), "another dimension's ground is not drawn: {r} {g} {b}");
    // The camera gone into its dimension: it is drawn there, though lit only by that dimension's sky, the sun
    // being the level's.
    world.insert(camera, InDimension(DimensionId(1)));
    let pixels = render(&mut renderer, &world, 3);
    keep_image("voxel field seen in its dimension.png", &pixels);
    let [r, g, b] = rgb_at(&pixels, px, py);
    assert!(g > r + 20 && g > b + 20, "its ground is drawn: {r} {g} {b}");
}

#[test]
fn floating_rocks_hang_over_an_endless_volume_round_the_camera() {
    let Some(mut renderer) = renderer() else { return };
    let mut world = ground_from_above(true, 8.0, 8.0);
    let volume = world.query_ref::<(voxear_ecs::Entity, &VoxelVolume)>().into_iter().next().unwrap().0;
    render(&mut renderer, &world, 1);
    let without = renderer.stats().voxels;
    let rocks = voxear_render::VoxelRocks { spacing: 30.0, how_often: 1.0, size: [3.0, 6.0], most: 12, ..Default::default() };
    world.get_mut::<VoxelVolume>(volume).unwrap().rocks = Some(rocks);
    render(&mut renderer, &world, 2);
    let with = renderer.stats().voxels;
    assert_eq!(with.volumes, without.volumes + 12, "the twelve that matter most are drawn: {with:?}");
    assert!(with.bytes > without.bytes, "{with:?} against {without:?}");
    // Taken off again, they go.
    world.get_mut::<VoxelVolume>(volume).unwrap().rocks = None;
    render(&mut renderer, &world, 2);
    assert_eq!(renderer.stats().voxels.volumes, without.volumes);
}

/// Ground with grass and flowers seen straight down from 12 m over `(x, z)`,
/// on a volume at the world's middle: endless, or 16 m square.
fn ground_from_above(endless: bool, x: f32, z: f32) -> World {
    let mut world = World::new();
    let ground = VoxelGround { height: 2.0, hills: 1.0, grass: 0.6, flowers: 0.3, ..VoxelGround::default() };
    let volume = VoxelVolume {
        size: Vec3::new(16.0, 8.0, 16.0),
        ground: Some(ground),
        endless,
        reach: 24.0,
        ..VoxelVolume::default()
    };
    world.spawn((volume, Transform::default()));
    let down = Quat::from_rotation_x(std::f32::consts::FRAC_PI_2);
    world.spawn((Camera::default(), Transform::new(Vec3::new(x, 14.0, z), down, Vec3::ONE)));
    let towards_sun = Vec3::new(-35f32.to_radians().cos(), 35f32.to_radians().sin(), 0.0);
    let sun = Quat::from_rotation_arc(Vec3::Z, -towards_sun);
    world.spawn((Light::directional(Vec3::ONE, 3.0), Transform::new(Vec3::ZERO, sun, Vec3::ONE)));
    world.insert_resource(Sky { ambient: 0.3, ..Sky::default() });
    let anti_aliasing = AntiAliasing { mode: AntiAliasingMode::Off, ..AntiAliasing::default() };
    world.insert_resource(PostProcess { anti_aliasing, ..PostProcess::neutral() });
    world
}

#[test]
fn an_endless_volumes_ground_made_on_the_gpu_is_the_ground_a_volume_makes_on_the_cpu() {
    let Some(mut first) = renderer() else { return };
    let made_here = render(&mut first, &ground_from_above(false, 8.0, 8.0), 3);
    drop(first);
    let Some(mut second) = renderer() else { return };
    let endless = render(&mut second, &ground_from_above(true, 8.0, 8.0), 3);
    keep_image("voxel ground on the cpu.png", &made_here);
    keep_image("voxel ground on the gpu.png", &endless);
    // Over the middle of the 16 m square, well inside it: the same ground, flowers and shadows.
    let (mut far, mut count) = (0, 0);
    for y in HEIGHT / 4..HEIGHT * 3 / 4 {
        for x in WIDTH / 2 - HEIGHT / 4..WIDTH / 2 + HEIGHT / 4 {
            let (a, b) = (rgb_at(&made_here, x, y), rgb_at(&endless, x, y));
            far += usize::from((0..3).any(|i| (a[i] - b[i]).abs() > 24));
            count += 1;
        }
    }
    // The volume made on the CPU is drawn a few hundred pixels otherwise from one run to the next where a ray grazes
    // a blade of grass, and a ray worked out a little otherwise moves which: about 110 to 180 differed, and with the
    // light through the blades, which sets a blade's sides further apart, about 330, as often brighter as darker.
    assert!(far * 50 < count, "{far} of {count} pixels differ by more than 24 levels");
    let [r, g, b] = rgb_at(&endless, WIDTH / 2, HEIGHT / 2);
    assert!(g > r && g > b, "grass under the camera: {r} {g} {b}");
}

#[test]
fn an_endless_volume_makes_its_ground_round_the_camera_wherever_it_goes() {
    let Some(mut renderer) = renderer() else { return };
    let mut world = ground_from_above(true, 8.0, 8.0);
    render(&mut renderer, &world, 1);
    let camera = world.query_ref::<(voxear_ecs::Entity, &Camera)>().into_iter().next().unwrap().0;
    // Two hundred metres east and as far south of where it started, and below the world's middle.
    world.get_mut::<Transform>(camera).unwrap().position = Vec3::new(208.0, 14.0, -192.0);
    let pixels = render(&mut renderer, &world, 2);
    keep_image("voxel ground moved.png", &pixels);
    // The sky is a mid grey here; ground is green, flowers, or grass in its blades' shadow.
    let sky = (0..HEIGHT)
        .step_by(8)
        .flat_map(|y| (0..WIDTH).step_by(8).map(move |x| (x, y)))
        .filter(|&(x, y)| {
            let [r, g, b] = rgb_at(&pixels, x, y);
            (r - g).abs() < 10 && (g - b).abs() < 10 && (100..180).contains(&r)
        })
        .count();
    let all = (HEIGHT / 8 * WIDTH / 8) as usize;
    assert!(sky * 100 < all, "ground under all of the view: {sky} of {all} pixels are sky");
    assert!(renderer.stats().voxels.bytes > 0);
}

/// `world` with its Rivers node taken out, its ground wired straight into
/// its Output: the ground the GPU makes of it, which runs no rivers.
fn without_rivers(world: &WorldGen) -> WorldGen {
    let mut graph = world.graph().clone();
    let output = graph.output().expect("an output").id;
    let rivers = graph.link_into(output, Output::HEIGHT).expect("its ground").from;
    if let Some(ground) = graph.link_into(rivers, Rivers::GROUND).copied() {
        assert!(graph.connect(ground.from, ground.output, output, Output::HEIGHT));
        graph.disconnect(output, Output::WATER);
        graph.disconnect(output, Output::FALLS);
    }
    WorldGen::new(world.seed(), world.scale(), world.sea_level(), graph)
}

/// Where in `world` a river's water stands at least `deep` metres over its
/// bed, the nearest the middle of those looked at, every 8 m within 640 m:
/// the place, and how high its water and its bed are.
fn river_in(world: &WorldGen, deep: f32) -> ([f32; 2], f32, f32) {
    let (mut xs, mut zs) = (Vec::new(), Vec::new());
    for j in 0..160 {
        for i in 0..160 {
            xs.push(i as f32 * 8.0 - 640.0);
            zs.push(j as f32 * 8.0 - 640.0);
        }
    }
    let (water, _) = world.water(&xs, &zs).expect("its water wired in");
    let mut heights = vec![0.0; xs.len()];
    world.heights(&xs, &zs, &mut heights);
    let found = (0..xs.len())
        .filter(|&i| water[i] - heights[i] > deep)
        .min_by(|&a, &b| xs[a].hypot(zs[a]).total_cmp(&xs[b].hypot(zs[b])))
        .expect("a river deep enough");
    ([xs[found], zs[found]], water[found], heights[found])
}

#[test]
fn an_endless_volumes_ground_is_cut_by_its_generators_rivers_with_their_water_over_it() {
    let Some(mut renderer) = renderer() else { return };
    let rivered = Arc::new(starter("Rolling Hills"));
    let ([x, z], water, bed) = river_in(&rivered, 0.8);
    // Straight down from 8 m over the river's water, the volume's floor 24 m under its bed, its water smooth.
    let mut scene = generated_view(rivered.clone(), x, z, water - bed + 8.0, 90.0);
    let mut bare = generated_view(rivered.clone(), x, z, water - bed + 8.0, 90.0);
    for volume in bare.query::<&mut VoxelVolume>() {
        volume.generator.as_mut().unwrap().world = Arc::new(rivered.without_rivers());
    }
    for volume in scene.query::<&mut VoxelVolume>().into_iter().chain(bare.query::<&mut VoxelVolume>()) {
        volume.water = voxear_render::VoxelWaterLook::Smooth;
    }
    let volume = |scene: &World| scene.query_ref::<&VoxelVolume>().into_iter().next().unwrap().clone();
    let camera = scene.query_ref::<(&Camera, &Transform)>().into_iter().next().unwrap().1.position;
    // The ray worked out on the CPU meets the bed the rivers cut, as deep as the generator makes it.
    let down = -Vec3::Y;
    let hit = voxear_render::voxel_raycast(&volume(&scene), Vec3::ZERO, camera, down, 100.0).expect("the bed");
    let uncut = voxear_render::voxel_raycast(&volume(&bare), Vec3::ZERO, camera, down, 100.0).expect("the ground");
    eprintln!(
        "river at {x} {z}: water {water:.2}, bed {bed:.2}; met at {:.2}, uncut {:.2}",
        hit.point.y, uncut.point.y
    );
    assert!((hit.point.y - 24.0).abs() < 0.25, "the ray meets the bed at {:.2}, not 24", hit.point.y);
    assert!(uncut.point.y > hit.point.y + 0.5, "the ground without the rivers stands higher");
    let cut = render(&mut renderer, &scene, 3);
    let squares = renderer.stats().voxels.water_squares;
    keep_image("river from above.png", &cut);
    let uncut_pixels = render(&mut renderer, &bare, 3);
    keep_image("river taken out from above.png", &uncut_pixels);
    assert!(squares > 0, "water over the river");
    assert_eq!(renderer.stats().voxels.water_squares, 0, "no water without the rivers");
    let middle = |a: &[u8], b: &[u8]| {
        (0..40)
            .flat_map(|dy| (0..40).map(move |dx| (WIDTH / 2 + dx - 20, HEIGHT / 2 + dy - 20)))
            .filter(|&(x, y)| (0..3).any(|i| (rgb_at(a, x, y)[i] - rgb_at(b, x, y)[i]).abs() > 20))
            .count()
    };
    let changed = middle(&cut, &uncut_pixels);
    assert!(changed > 800, "the river shows under the camera: {changed} of 1600 pixels changed");
    // A ball of rock filled where the ray met the bed stands up out of the water under the camera.
    let mut filled = scene;
    filled.query::<&mut VoxelVolume>().into_iter().next().unwrap().edits =
        VoxelEdits::from(vec![VoxelEdit::ball(hit.point, water - bed + 0.6, Some(VoxelMaterial::Rock))]);
    let rock = render(&mut renderer, &filled, 3);
    keep_image("river filled from above.png", &rock);
    let risen = middle(&cut, &rock);
    assert!(risen > 400, "the rock filled where the ray met the bed shows: {risen} of 1600 pixels changed");
}

fn starter(name: &str) -> WorldGen {
    let found = starters().into_iter().find(|starter| starter.name == name).expect("a starter of that name");
    found.world(7, 1.0)
}

#[test]
fn a_generators_ground_and_climate_on_the_gpu_are_the_cpus() {
    let Some(renderer) = renderer() else { return };
    let worlds = [
        ("Rolling Hills", without_rivers(&starter("Rolling Hills"))),
        ("Battlefield Plains", without_rivers(&starter("Battlefield Plains"))),
        ("Alpine", without_rivers(&starter("Alpine"))),
        ("Archipelago", without_rivers(&starter("Archipelago"))),
        ("Canyons", without_rivers(&starter("Canyons"))),
        ("an Alpine landmass", WorldGen::from(Landmass { seed: 3, ..Preset::Alpine.landmass() })),
    ];
    // A landmass's own gullies are not joined: each octave turns where the one before has a floor, so its ground
    // steps there, and a rounding either side of a floor lands on the other side of the step.
    let stepped = |name: &str| name.contains("landmass");
    // Places a voxel apart in a patch of ground, and others kilometres apart.
    let mut places: Vec<[f32; 2]> =
        (0..64 * 64).map(|i| [(i % 64) as f32 / 16.0 + 100.0, (i / 64) as f32 / 16.0 - 40.0]).collect();
    places.extend((0..4096).map(|i| [(i % 64) as f32 * 157.3 - 5000.0, (i / 64) as f32 * 149.1 - 4700.0]));
    for (name, world) in &worlds {
        let asked: Vec<[f32; 3]> = places.iter().map(|&[x, z]| [x, 0.0, z]).collect();
        let made = renderer.generated_on_gpu(world, &asked, 1.0 / 16.0).expect("the generator runs on the GPU");
        let xs: Vec<f32> = places.iter().map(|place| place[0]).collect();
        let zs: Vec<f32> = places.iter().map(|place| place[1]).collect();
        let mut heights = vec![0.0; places.len()];
        world.heights(&xs, &zs, &mut heights);
        let (mut warmth, mut wetness) = (vec![0.0; places.len()], vec![0.0; places.len()]);
        world.climates(&xs, &zs, &heights, &mut warmth, &mut wetness);
        let (mut furthest, mut same, mut near, mut low, mut high) = (0.0f32, 0, 0, f32::MAX, f32::MIN);
        for (at, gpu) in made.iter().enumerate() {
            let apart = (gpu[0] - heights[at]).abs();
            furthest = furthest.max(apart);
            same += usize::from(gpu[0] == heights[at]);
            near += usize::from(apart < (heights[at].abs() * 1e-5).max(0.001));
            (low, high) = (low.min(heights[at]), high.max(heights[at]));
            assert!((gpu[1] - warmth[at]).abs() < 0.01, "{name}: {} °C on the GPU, {} on the CPU", gpu[1], warmth[at]);
            assert!(
                (gpu[2] - wetness[at]).abs() < 0.001,
                "{name}: {} wet on the GPU, {} on the CPU",
                gpu[2],
                wetness[at]
            );
        }
        eprintln!(
            "{name}: heights {low:.1} to {high:.1} m, {same} of {} the same to the bit, {near} within a millimetre, at most {furthest} m apart",
            places.len()
        );
        assert!(high - low > 5.0, "{name}: the ground rises and falls");
        // Each rounding the GPU does its own way moves a height by a hair; a terrace or a steep curve can make a
        // centimetre of it, a sixth of a voxel at 16 a metre.
        let (most, share) = if stepped(name) { (1.0, 970) } else { (0.02, 985) };
        assert!(furthest < most, "{name}: the GPU's heights are as much as {furthest} m from the CPU's");
        assert!(
            near * 1000 >= places.len() * share,
            "{name}: {near} of {} heights within a millimetre, or a hundred-thousandth of their height",
            places.len()
        );
    }
}

/// A generator whose ground is output `port` of a node of `kind`, with
/// output 0 of a node of each of `sources` wired into its inputs in order.
fn node_world(kind: NodeKind, port: usize, sources: &[NodeKind]) -> WorldGen {
    let mut graph = Graph::default();
    let sources: Vec<_> = sources.iter().map(|source| graph.add(source.clone(), [0.0, 0.0])).collect();
    let node = graph.add(kind, [200.0, 0.0]);
    for (input, source) in sources.iter().enumerate() {
        assert!(graph.connect(*source, 0, node, input), "input {input} takes a field");
    }
    let output = graph.add(NodeKind::Output(Output::default()), [400.0, 0.0]);
    assert!(graph.connect(node, port, output, Output::HEIGHT), "output {port} is a field");
    WorldGen::new(5, 1.0, 0.0, graph)
}

#[test]
fn peaks_plateaus_smoothing_world_edges_and_painted_maps_on_the_gpu_are_the_cpus() {
    use voxear_terrain::generate::{
        nodes::{EdgeShape, Noise, PaintedMapKind, PaintedMapNode, Peaks, Plateaus, Smooth, WorldEdge},
        painted::{Painted, PaintedMaps},
    };
    let Some(renderer) = renderer() else { return };
    // Hills painted high round (100, 100), land painted low along a strip, a biome painted in a patch.
    let painted = Painted::new(9, PaintedMaps::default());
    painted.change(|maps| {
        maps.height.paint([100.0, 100.0], 300.0, 0.5, &|_, cover| Some(cover * 120.0));
        maps.land.paint([-400.0, 50.0], 250.0, 0.2, &|_, cover| Some(1.0 - cover));
        maps.biome.paint([0.0, -200.0], 180.0, 0.0, &|_, _| Some(7.0));
    });
    let read = |map: PaintedMapKind, default: f32| {
        NodeKind::PaintedMap(PaintedMapNode { map, default, painted: Some(painted.clone()) })
    };
    let rough = NodeKind::Noise(Noise { size: 30.0, low: -20.0, high: 20.0, ..Noise::default() });
    let plateaus = Plateaus { river: 4.0, canyon: 30.0, ramps: 0.6, rim: 1.5, wander: 0.6, ..Plateaus::default() };
    let worlds = [
        ("peaks", node_world(NodeKind::Peaks(Peaks::default()), Peaks::HEIGHT, &[])),
        (
            "peaks' crests",
            node_world(NodeKind::Peaks(Peaks { sharpness: 0.8, ..Peaks::default() }), Peaks::CRESTS, &[]),
        ),
        ("plateaus", node_world(NodeKind::Plateaus(plateaus.clone()), Plateaus::HEIGHT, &[])),
        ("plateaus' walls", node_world(NodeKind::Plateaus(plateaus.clone()), Plateaus::WALLS, &[])),
        ("plateaus' floor", node_world(NodeKind::Plateaus(Plateaus { rim: -2.0, ..plateaus }), Plateaus::FLOOR, &[])),
        ("smoothed noise", node_world(NodeKind::Smooth(Smooth { radius: 12.0 }), 0, &[rough.clone()])),
        (
            "a sea past the edge",
            node_world(NodeKind::WorldEdge(WorldEdge { width: 120.0, ..WorldEdge::default() }), 0, &[rough.clone()]),
        ),
        (
            "cliffs past the edge",
            node_world(
                NodeKind::WorldEdge(WorldEdge { shape: EdgeShape::Cliffs, level: 160.0, ..WorldEdge::default() }),
                0,
                &[rough.clone()],
            ),
        ),
        ("inside the edge", node_world(NodeKind::WorldEdge(WorldEdge::default()), 1, &[])),
        ("a painted height", node_world(read(PaintedMapKind::Height, -3.0), 0, &[])),
        ("a painted land", node_world(read(PaintedMapKind::Land, 0.5), 0, &[])),
        ("a painted biome", node_world(read(PaintedMapKind::Biome, -1.0), 0, &[])),
    ];
    // Places a voxel apart in a patch of ground, others a few metres apart over a kilometre, and others kilometres
    // apart.
    let mut places: Vec<[f32; 2]> =
        (0..64 * 64).map(|i| [(i % 64) as f32 / 16.0 + 100.0, (i / 64) as f32 / 16.0 - 40.0]).collect();
    places.extend((0..64 * 64).map(|i| [(i % 64) as f32 * 17.3 - 600.0, (i / 64) as f32 * 16.1 - 500.0]));
    places.extend((0..4096).map(|i| [(i % 64) as f32 * 157.3 - 5000.0, (i / 64) as f32 * 149.1 - 4700.0]));
    let xs: Vec<f32> = places.iter().map(|place| place[0]).collect();
    let zs: Vec<f32> = places.iter().map(|place| place[1]).collect();
    let asked: Vec<[f32; 3]> = places.iter().map(|&[x, z]| [x, 0.0, z]).collect();
    let mut failed = Vec::new();
    for (name, world) in &worlds {
        let made = renderer.generated_on_gpu(world, &asked, 1.0 / 16.0).expect("the generator runs on the GPU");
        let mut heights = vec![0.0; places.len()];
        world.heights(&xs, &zs, &mut heights);
        let (mut furthest, mut near, mut far, mut low, mut high) = (0.0f32, 0, 0, f32::MAX, f32::MIN);
        for (at, gpu) in made.iter().enumerate() {
            let apart = (gpu[0] - heights[at]).abs();
            furthest = furthest.max(apart);
            near += usize::from(apart < (heights[at].abs() * 1e-5).max(0.001));
            far += usize::from(apart > 0.05);
            (low, high) = (low.min(heights[at]), high.max(heights[at]));
        }
        eprintln!(
            "{name}: {low:.2} to {high:.2}, {near} of {} within a millimetre, {far} over 5 cm apart, at most {furthest}",
            places.len()
        );
        // Each rounding the GPU does its own way moves a height by a hair, more on heights of a kilometre; a wall's
        // foot, a stair's tread or a summit's cell lands on the other side of its line where a rounding differs, a
        // few places in ten thousand.
        if high <= low || near * 1000 < places.len() * 980 || far * 1000 > places.len() {
            failed.push(*name);
        }
    }
    assert!(failed.is_empty(), "not the CPU's on the GPU: {failed:?}");
}

#[test]
fn the_biome_an_endless_volume_picks_on_the_gpu_is_the_world_of_blocks_on_the_cpu() {
    use voxear_terrain::generate::{
        BiomeBlocks, BiomeDef, Biomes, WorldBiomes,
        biomes::Place,
        painted::{Painted, PaintedMaps},
    };
    let Some(renderer) = renderer() else { return };
    let world = without_rivers(&starter("Rolling Hills"));
    // Four biomes by warmth and wetness, one keeping to the hilltops, and the second painted over a patch.
    let biome = |temperature: [f32; 2], humidity: [f32; 2], height: Option<[f32; 2]>| BiomeDef {
        temperature,
        humidity,
        height,
        ..BiomeDef::default()
    };
    let list = vec![
        biome([-30.0, 5.0], [0.0, 1.0], None),
        biome([5.0, 15.0], [0.0, 0.5], None),
        biome([5.0, 15.0], [0.5, 1.0], None),
        biome([15.0, 40.0], [0.0, 1.0], None),
        biome([-30.0, 40.0], [0.0, 1.0], Some([60.0, 400.0])),
    ];
    let painted = Painted::new(11, PaintedMaps::default());
    painted.change(|maps| maps.biome.paint([300.0, -200.0], 200.0, 0.0, &|_, _| Some(1.0)));
    let biomes = WorldBiomes {
        biomes: Biomes::new(list, 12.0, 0.4, 7),
        blocks: vec![BiomeBlocks::default(); 5],
        regions: None,
        painted: Some(painted),
    };
    let gpu = biomes.gpu([1, 2, 3], 3, 1.0);
    let voxel_biomes = VoxelBiomes { colours: vec![[100; 3]; gpu.blocks.len()], words: gpu.words };
    let places: Vec<[f32; 2]> =
        (0..8192).map(|i| [(i % 128) as f32 * 9.7 - 300.0, (i / 128) as f32 * 11.3 - 500.0]).collect();
    let picked = renderer.biomes_on_gpu(&world, &voxel_biomes, &places).expect("biomes on the GPU");
    let (mut same, mut twins, mut seen) = (0, 0, [0usize; 5]);
    for (at, &[x, z]) in places.iter().enumerate() {
        let height = world.height_at(x, z);
        let (temperature, humidity) = world.climate(x, z, height);
        let place = Place { temperature, humidity, above_sea: height - world.sea_level(), sunk: 0.0 };
        let cpu = biomes.index_at(x, z, place).map_or(-1, |index| index as i32);
        same += usize::from(cpu == picked[at]);
        // And the CPU's own twin of the GPU's, as collision and rays place trees by.
        let twin = voxel_biomes.biome_of(x, z, temperature, humidity, height - world.sea_level());
        twins += usize::from(twin.map_or(-1, |index| index as i32) == cpu);
        if let Ok(index) = usize::try_from(cpu) {
            seen[index] += 1;
        }
    }
    eprintln!("{same} of {} the same, {twins} on the CPU's twin; the CPU's biomes {seen:?}", places.len());
    assert!(twins * 1000 >= places.len() * 995, "{twins} of {} the same on the CPU's twin", places.len());
    assert!(seen.iter().filter(|&&count| count > 0).count() >= 3, "several biomes: {seen:?}");
    // A place on a border may fall either side of it by a rounding.
    assert!(same * 1000 >= places.len() * 995, "{same} of {} the same", places.len());
}

#[test]
fn the_biome_biome_nodes_lay_is_the_one_an_endless_volume_picks_on_the_gpu() {
    use voxear_terrain::generate::{
        BiomeBlocks, BiomeDef, Biomes, WorldBiomes, WorldGen,
        biomes::Place,
        written_biomes::{Laid, write_biomes},
    };
    let Some(renderer) = renderer() else { return };
    let raw = without_rivers(&starter("Rolling Hills"));
    // Three biomes by warmth, one over the hilltops, written into the generator as Biome nodes.
    let biome = |temperature: [f32; 2], height: Option<[f32; 2]>| BiomeDef {
        temperature,
        humidity: [0.0, 1.0],
        height,
        ..BiomeDef::default()
    };
    let list = vec![
        biome([-30.0, 9.0], None),
        biome([9.0, 40.0], None),
        biome([-30.0, 40.0], Some([45.0, 400.0])),
    ];
    let laid: Vec<Laid> = list.iter().enumerate().map(|(at, def)| Laid::of(&format!("b{at}"), def)).collect();
    let graph = write_biomes(raw.graph(), raw.sea_level(), &laid, &[]).expect("written");
    let world = Arc::new(WorldGen::new(raw.seed(), raw.scale(), raw.sea_level(), graph));
    let program = world.gpu_program().expect("it runs on the GPU");
    assert_ne!(program.rock & voxear_terrain::generate::BIOMES_IN_ROCK, 0, "the biome rides in the rock's row");
    // The nodes' order: each biome by the number of the node laying it.
    let order: Vec<usize> =
        world.biome_layers().iter().map(|layer| layer.unwrap()[1..].parse::<usize>().unwrap()).collect();
    let numbered: Vec<BiomeDef> = order.iter().map(|&at| list[at].clone()).collect();
    let biomes = WorldBiomes {
        biomes: Biomes::new(numbered, 12.0, 0.4, 7).laid_by(world.clone()),
        blocks: vec![BiomeBlocks::default(); 3],
        regions: None,
        painted: None,
    };
    let gpu = biomes.gpu([1, 2, 3], 3, 1.0);
    let voxel_biomes = VoxelBiomes { colours: vec![[100; 3]; gpu.blocks.len()], words: gpu.words };
    let places: Vec<[f32; 2]> =
        (0..8192).map(|i| [(i % 128) as f32 * 9.7 - 300.0, (i / 128) as f32 * 11.3 - 500.0]).collect();
    let picked = renderer.biomes_on_gpu(&world, &voxel_biomes, &places).expect("biomes on the GPU");
    let (xs, zs): (Vec<f32>, Vec<f32>) = places.iter().map(|&[x, z]| (x, z)).unzip();
    let laid = biomes.laid_at(&xs, &zs).expect("laid by its nodes");
    let (mut same, mut twins, mut seen) = (0, 0, [0usize; 3]);
    for (at, &[x, z]) in places.iter().enumerate() {
        let height = world.height_at(x, z);
        let (temperature, humidity) = world.climate(x, z, height);
        let place = Place { temperature, humidity, above_sea: height - world.sea_level(), sunk: 0.0 };
        let cpu = biomes.index_at(x, z, place);
        assert_eq!(cpu, laid[at], "one place and a batch alike");
        let cpu = cpu.map_or(-1, |index| index as i32);
        same += usize::from(cpu == picked[at]);
        let twin = voxel_biomes.laid_or_biome_of(x, z, Some(laid[at]), temperature, humidity, 0.0);
        twins += usize::from(twin.map_or(-1, |index| index as i32) == cpu);
        if let Ok(index) = usize::try_from(cpu) {
            seen[index] += 1;
        }
    }
    eprintln!("{same} of {} the same; the CPU's biomes {seen:?}", places.len());
    assert_eq!(twins, places.len());
    assert!(seen.iter().all(|&count| count > 0), "every biome somewhere: {seen:?}");
    assert!(same * 1000 >= places.len() * 995, "{same} of {} the same", places.len());
}

/// An endless volume made by a starter generator, seen from `height` metres
/// over its ground at `(x, z)` and looking down at `pitch` degrees.
fn generated_view(world: Arc<WorldGen>, x: f32, z: f32, height: f32, pitch: f32) -> World {
    let ground = world.height_at(x, z);
    let mut scene = World::new();
    let volume = VoxelVolume {
        size: Vec3::new(16.0, 48.0, 16.0),
        ground: Some(VoxelGround { grass: 0.5, flowers: 0.2, ..VoxelGround::default() }),
        endless: true,
        reach: 48.0,
        generator: Some(VoxelGenerator { world, floor: ground - 24.0, at: [0.0, 0.0], biomes: None }),
        ..VoxelVolume::default()
    };
    scene.spawn((volume, Transform::default()));
    let look = Quat::from_rotation_x(pitch.to_radians());
    scene.spawn((Camera::default(), Transform::new(Vec3::new(x, 24.0 + height, z), look, Vec3::ONE)));
    let towards_sun = Vec3::new(-35f32.to_radians().cos(), 35f32.to_radians().sin(), 0.3).normalize();
    let sun = Quat::from_rotation_arc(Vec3::Z, -towards_sun);
    scene.spawn((Light::directional(Vec3::ONE, 3.0), Transform::new(Vec3::ZERO, sun, Vec3::ONE)));
    scene.insert_resource(Sky { ambient: 0.3, ..Sky::default() });
    let anti_aliasing = AntiAliasing { mode: AntiAliasingMode::Off, ..AntiAliasing::default() };
    scene.insert_resource(PostProcess { anti_aliasing, ..PostProcess::neutral() });
    scene
}

#[test]
fn the_water_of_an_endless_volumes_rivers_is_found_where_it_is_drawn_with_its_current() {
    let rivered = Arc::new(starter("Rolling Hills"));
    let ([x, z], water, bed) = river_in(&rivered, 0.8);
    let scene = generated_view(rivered.clone(), x, z, 8.0, 90.0);
    let volume = scene.query_ref::<&VoxelVolume>().into_iter().next().unwrap().clone();
    // The volume's floor is 24 m under the river's bed.
    let (top, bottom) = (24.0 + water - bed, 24.0);
    let at = |y: f32| voxear_render::voxel_water_at(&volume, Vec3::ZERO, Vec3::new(x, y, z));
    let found = at(bottom + 0.1).expect("the river's water");
    assert!((found.height - top).abs() < 0.15, "its surface at {:.2}, not {top:.2}", found.height);
    // Its current runs as the generator's does there, worked out from the points its water is drawn from.
    let [cx, cz] = rivered.current(x, z).expect("its current");
    let current = Vec3::new(cx, 0.0, cz);
    eprintln!("river at {x} {z}: surface {:.2} of {top:.2}, current {} of {current}", found.height, found.current);
    if current.length() > 0.5 {
        assert!(found.current.normalize().dot(current.normalize()) > 0.8, "{} along {current}", found.current);
    }
    assert!((found.current.length() - current.length()).abs() < 0.6, "{} as fast as {current}", found.current);
    // Between the points, read smoothly from them, as near the generator's own water.
    let (bx, bz) = (x + 0.23, z + 0.31);
    let (own, _) = rivered.water(&[bx], &[bz]).unwrap();
    let between = voxear_render::voxel_water_at(&volume, Vec3::ZERO, Vec3::new(bx, bottom + 0.1, bz)).unwrap();
    assert!((between.height - (24.0 + own[0] - bed)).abs() < 0.1, "{} between the points", between.height);
    // Over it the same surface; deep under its bed, none; nor on a hill far from water, nor under the floor.
    assert_eq!(at(top + 20.0).map(|water| water.height), Some(found.height));
    assert!(at(bottom - 3.0).is_none(), "no water 3 m under the bed");
    assert!(voxear_render::voxel_water_at(&volume, Vec3::ZERO, Vec3::new(x, -1.0, z)).is_none());
    let hill = (0..4000)
        .map(|i| [(i % 64) as f32 * 9.0 - 300.0, (i / 64) as f32 * 9.0 - 300.0])
        .max_by(|a, b| rivered.height_at(a[0], a[1]).total_cmp(&rivered.height_at(b[0], b[1])))
        .unwrap();
    let up = Vec3::new(hill[0], 24.0 + rivered.height_at(hill[0], hill[1]) - bed + 1.0, hill[1]);
    assert!(voxear_render::voxel_water_at(&volume, Vec3::ZERO, up).is_none(), "no water on the hilltop at {hill:?}");
    // Without rivers, none.
    let mut bare = volume.clone();
    bare.generator.as_mut().unwrap().world = Arc::new(rivered.without_rivers());
    assert!(voxear_render::voxel_water_at(&bare, Vec3::ZERO, Vec3::new(x, bottom + 0.1, z)).is_none());
}

#[test]
fn an_endless_volume_has_its_generators_sea_where_the_level_has_no_ocean() {
    let Some(mut renderer) = renderer() else { return };
    let islands = Arc::new(starter("Archipelago"));
    let sea = islands.sea_level();
    // A shore with the sea 3 m deep 24 m off towards +x, seen from 3 m over the sea, looking out across it.
    let coast = (0..160_000)
        .map(|i| [(i % 400) as f32 * 4.0 - 800.0, (i / 400) as f32 * 4.0 - 800.0])
        .find(|&[x, z]| (islands.height_at(x, z) - sea).abs() < 0.5 && islands.height_at(x + 24.0, z) < sea - 3.0)
        .expect("a shore");
    let from = [coast[0] - 6.0, coast[1]];
    let mut scene =
        generated_view(islands.clone(), from[0], from[1], sea - islands.height_at(from[0], from[1]) + 3.0, 12.0);
    let camera = scene.query::<(&Camera, &mut Transform)>().into_iter().next().unwrap().1;
    camera.rotation = Quat::from_rotation_y(std::f32::consts::FRAC_PI_2) * Quat::from_rotation_x(12f32.to_radians());
    let (volume, floor) = {
        let (entity, volume) = scene.query_ref::<(voxear_ecs::Entity, &VoxelVolume)>().into_iter().next().unwrap();
        (entity, volume.generator.as_ref().unwrap().floor)
    };
    let seas = voxear_render::ocean::seas(&scene);
    assert_eq!(seas.len(), 1, "the volume's sea");
    assert_eq!((seas[0].entity, seas[0].position.y), (volume, sea - floor));
    let with_sea = render(&mut renderer, &scene, 3);
    keep_image("generated sea.png", &with_sea);
    scene.get_mut::<VoxelVolume>(volume).unwrap().sea = false;
    assert!(voxear_render::ocean::seas(&scene).is_empty());
    let without = render(&mut renderer, &scene, 3);
    keep_image("generated sea turned off.png", &without);
    // Out across the water, under the horizon: the sea's water where there was its floor.
    let (w, h) = (WIDTH as usize, HEIGHT as usize);
    let (mut changed, mut bluer, mut all) = (0, 0, 0);
    for y in h * 55 / 100..h * 70 / 100 {
        for x in w / 4..w * 3 / 4 {
            let at = (y * w + x) * 4;
            let (a, b) = (&with_sea[at..at + 3], &without[at..at + 3]);
            all += 1;
            changed += usize::from(a.iter().zip(b).map(|(a, b)| a.abs_diff(*b) as u32).sum::<u32>() > 24);
            bluer += usize::from(i32::from(a[2]) - i32::from(a[0]) > i32::from(b[2]) - i32::from(b[0]));
        }
    }
    eprintln!("out to sea: {changed} of {all} pixels changed, {bluer} bluer");
    assert!(changed * 2 > all, "the sea shows: {changed} of {all} pixels changed");
    assert!(bluer * 2 > all, "the sea's water is bluer than its floor: {bluer} of {all}");
}

#[test]
fn an_endless_volume_made_by_a_starter_generator_shows_its_ground() {
    let Some(mut renderer) = renderer() else { return };
    let hills = Arc::new(starter("Rolling Hills"));
    // Straight down from 14 m: the generator's ground under all of the view, grass on it.
    let pixels = render(&mut renderer, &generated_view(hills.clone(), 8.0, 8.0, 14.0, 90.0), 3);
    keep_image("generated ground from above.png", &pixels);
    let (mut green, mut sky, mut all) = (0, 0, 0);
    for y in (0..HEIGHT).step_by(4) {
        for x in (0..WIDTH).step_by(4) {
            let [r, g, b] = rgb_at(&pixels, x, y);
            green += usize::from(g > r + 8 && g > b + 8);
            sky += usize::from((r - g).abs() < 10 && (g - b).abs() < 10 && (100..180).contains(&r));
            all += 1;
        }
    }
    assert!(sky * 100 < all, "ground under all of the view: {sky} of {all} are sky");
    assert!(green * 2 > all, "grass over most of it: {green} of {all} green");
    assert!(renderer.stats().voxels.bytes > 0);
    // Across the hills from 3 m over the ground: ground to the horizon of the reach, and sky over it.
    let pixels = render(&mut renderer, &generated_view(hills, 8.0, 8.0, 3.0, 12.0), 3);
    keep_image("generated ground across.png", &pixels);
    let [r, g, b] = rgb_at(&pixels, WIDTH / 2, HEIGHT - 10);
    assert!(g > r && g > b, "grass at the foot of the view: {r} {g} {b}");
    // Alpine where its ground is steep: rock on the slopes, grey, among the grass.
    let alpine = Arc::new(starter("Alpine"));
    let steep = (0..4000)
        .map(|i| [(i % 64) as f32 * 23.0 + 300.0, (i / 64) as f32 * 23.0 + 300.0])
        .find(|&[x, z]| (alpine.height_at(x + 2.0, z) - alpine.height_at(x - 2.0, z)).abs() > 5.0)
        .expect("steep ground in the mountains");
    let pixels = render(&mut renderer, &generated_view(alpine, steep[0], steep[1], 10.0, 60.0), 3);
    keep_image("generated mountainside.png", &pixels);
    let grey = (0..HEIGHT)
        .step_by(4)
        .flat_map(|y| (0..WIDTH).step_by(4).map(move |x| (x, y)))
        .filter(|&(x, y)| {
            let [r, g, b] = rgb_at(&pixels, x, y);
            (r - g).abs() < 12 && (g - b).abs() < 12 && r > 40 && r < 200
        })
        .count();
    assert!(grey * 10 > 14400, "rock on the mountainside: {grey} of 14400 grey");
}

/// Measures what an endless volume's height costs on the same ground, Rolling
/// Hills with oaks and pines at reach 64, 48 m tall and taller: its bytes, a
/// still view's passes looking along the ground and up at the sky (the least
/// of 60 frames) and the making while flying at 10 m/s.
/// Run by hand: `cargo test -p voxear_render --test voxels measure_how_tall -- --ignored --nocapture`.
#[test]
#[ignore]
fn measure_how_tall_an_endless_volume_is() {
    let Ok(mut renderer) = Renderer::new_offscreen(1920, 1080, &RendererSettings::default()) else { return };
    let hills = Arc::new(starter("Rolling Hills"));
    for tall in [48.0, 128.0, 320.0, 512.0] {
        for pitch in [8.0, -40.0] {
            let mut scene = generated_view(hills.clone(), 8.0, 8.0, 2.0, pitch);
            for volume in scene.query::<&mut VoxelVolume>() {
                volume.reach = 64.0;
                volume.trees = oaks_and_pines();
                volume.size.y = tall;
            }
            renderer.render(&scene, 0.0).unwrap();
            assert!(renderer.make_voxel_volumes(&scene, std::time::Duration::from_secs(60)).unwrap());
            let mut least: std::collections::BTreeMap<String, f32> = Default::default();
            let mut frame = f32::MAX;
            for i in 0..90 {
                renderer.render(&scene, i as f32 / 60.0).unwrap();
                if i >= 30 {
                    for (pass, ms) in renderer.timings() {
                        if pass.contains("oxel") {
                            let kept = least.entry(pass.clone()).or_insert(f32::MAX);
                            *kept = kept.min(*ms);
                        }
                    }
                    frame = frame.min(renderer.gpu_frame_ms());
                }
            }
            let bytes = renderer.stats().voxels.bytes / 1_000_000;
            eprintln!("{tall} m, pitch {pitch}: {bytes} MB, frame {frame:.2} ms, {least:?}");
            if pitch > 0.0 {
                let mut making = Vec::new();
                for i in 0..360 {
                    let camera = scene.query::<(&Camera, &mut Transform)>().into_iter().next().unwrap().1;
                    camera.position.x += 10.0 / 60.0;
                    renderer.render(&scene, 2.0 + i as f32 / 60.0).unwrap();
                    if let Some((_, ms)) = renderer.timings().iter().find(|(pass, _)| pass == "Voxel world making") {
                        making.push(*ms);
                    }
                }
                making.sort_by(f32::total_cmp);
                if !making.is_empty() {
                    eprintln!("{tall} m: making on {} frames, median {:.2} ms", making.len(), making[making.len() / 2]);
                }
            }
        }
    }
}

/// Measures an endless volume made by a generator against one of its own
/// ground, at 1920×1080: the window made before the frames, the columns
/// made while flying, and a still view's passes, the least of 60 frames.
/// Run by hand: `cargo test -p voxear_render --test voxels measure -- --ignored --nocapture`.
#[test]
#[ignore]
fn measure_an_endless_volume_made_by_a_generator() {
    let Ok(mut renderer) = Renderer::new_offscreen(1920, 1080, &RendererSettings::default()) else { return };
    let hills = Arc::new(starter("Rolling Hills"));
    let caved = Arc::new(caved_alpine());
    let cases = [
        (false, hills.clone(), false),
        (true, hills.clone(), false),
        (true, hills.clone(), true),
        (true, caved, false),
    ];
    for (generated, world, trees) in cases {
        let caves = world.volume().is_some();
        let mut scene = generated_view(world, 8.0, 8.0, 2.0, 8.0);
        for volume in scene.query::<&mut VoxelVolume>() {
            volume.reach = 64.0;
            if trees {
                volume.trees = oaks_and_pines();
            }
            if !generated {
                volume.generator = None;
                volume.size.y = 16.0;
            }
        }
        if !generated {
            let camera = scene.query::<(&Camera, &mut Transform)>().into_iter().next().unwrap().1;
            camera.position.y = 6.0;
        }
        let name = match (generated, caves, trees) {
            (false, _, _) => "its own ground",
            (true, false, false) => "Rolling Hills",
            (true, false, true) => "Rolling Hills with oaks and pines",
            (true, true, _) => "Alpine with overhangs and caves",
        };
        let started = std::time::Instant::now();
        renderer.render(&scene, 0.0).unwrap();
        assert!(renderer.make_voxel_volumes(&scene, std::time::Duration::from_secs(60)).unwrap());
        let window = started.elapsed().as_secs_f32();
        // A still view: the least of 60 frames for each voxel pass and the whole frame.
        let mut least: std::collections::BTreeMap<String, f32> = Default::default();
        let mut frame = f32::MAX;
        for i in 0..90 {
            renderer.render(&scene, i as f32 / 60.0).unwrap();
            if i >= 30 {
                for (pass, ms) in renderer.timings() {
                    if pass.contains("oxel") {
                        let kept = least.entry(pass.clone()).or_insert(f32::MAX);
                        *kept = kept.min(*ms);
                    }
                }
                frame = frame.min(renderer.gpu_frame_ms());
            }
        }
        eprintln!("{name}: window made in {window:.2} s, {} MB", renderer.stats().voxels.bytes / 1_000_000);
        eprintln!("{name}: still view, least of 60: frame {frame:.2} ms, {least:?}");
        // Flying along x at 10 m/s for nine seconds: the making pass on the frames that make columns.
        let mut making = Vec::new();
        for i in 0..540 {
            let camera = scene.query::<(&Camera, &mut Transform)>().into_iter().next().unwrap().1;
            camera.position.x += 10.0 / 60.0;
            renderer.render(&scene, 2.0 + i as f32 / 60.0).unwrap();
            if let Some((_, ms)) = renderer.timings().iter().find(|(pass, _)| pass == "Voxel world making") {
                making.push(*ms);
            }
        }
        making.sort_by(f32::total_cmp);
        let most = match (caves, trees) {
            (true, _) => 4,
            (false, true) => 8,
            (false, false) => 16,
        };
        if !making.is_empty() {
            let median = making[making.len() / 2];
            eprintln!(
                "{name}: flying, making on {} of 540 frames: median {median:.2} ms, least {:.2}, most {:.2}; {:.3} ms a column at {} a frame",
                making.len(),
                making[0],
                making[making.len() - 1],
                median / most as f32,
                most
            );
        }
    }
}

#[test]
fn an_endless_volumes_rivers_drawn_as_voxels_of_water_show_its_water_and_not_its_squares() {
    let Some(mut renderer) = renderer() else { return };
    let rivered = Arc::new(starter("Rolling Hills"));
    let ([x, z], water, bed) = river_in(&rivered, 0.8);
    // Straight down from 8 m over the river's water, as smooth water and as voxels of water.
    let mut smooth = generated_view(rivered.clone(), x, z, water - bed + 8.0, 90.0);
    for volume in smooth.query::<&mut VoxelVolume>() {
        volume.water = voxear_render::VoxelWaterLook::Smooth;
    }
    let voxels = generated_view(rivered.clone(), x, z, water - bed + 8.0, 90.0);
    assert_eq!(
        voxels.query_ref::<&VoxelVolume>().into_iter().next().unwrap().water,
        voxear_render::VoxelWaterLook::Voxels
    );
    let drawn_smooth = render(&mut renderer, &smooth, 3);
    let made = renderer.stats().voxels.bytes;
    let drawn = render(&mut renderer, &voxels, 3);
    keep_image("river of voxels from above.png", &drawn);
    assert_eq!(renderer.stats().voxels.water_squares, 0, "its water is the columns' own");
    assert!(renderer.stats().voxels.bytes >= made, "the same room");
    // Water under the camera: green-blue, not the grass or gravel of the bed, and near what smooth water shows.
    let (mut watery, mut near) = (0, 0);
    for dy in 0..40 {
        for dx in 0..40 {
            let (px, py) = (WIDTH / 2 + dx - 20, HEIGHT / 2 + dy - 20);
            let [r, g, b] = rgb_at(&drawn, px, py);
            watery += usize::from(b > r && g > r);
            let smooth = rgb_at(&drawn_smooth, px, py);
            near += usize::from((0..3).all(|i| ([r, g, b][i] - smooth[i]).abs() < 60));
        }
    }
    assert!(watery > 1200, "water of voxels under the camera: {watery} of 1600 pixels");
    assert!(near > 800, "and about as dark as smooth water: {near} of 1600 pixels");
    // The CPU's ray goes through it to the bed, as through smooth water.
    let camera = voxels.query_ref::<(&Camera, &Transform)>().into_iter().next().unwrap().1.position;
    let volume = voxels.query_ref::<&VoxelVolume>().into_iter().next().unwrap().clone();
    let hit = voxear_render::voxel_raycast(&volume, Vec3::ZERO, camera, -Vec3::Y, 100.0).expect("the bed");
    assert!((hit.point.y - 24.0).abs() < 0.25, "the ray meets the bed at {:.2}", hit.point.y);
}

/// Measures what growing crops and keeping trees to World Areas costs, at
/// 1920×1080 on Rolling Hills with oaks and pines: with neither; with the
/// trees kept to a wood and the town kept clear among 24 areas of eight
/// corners each; and with wheat, cabbages and meadow grass as well. Each
/// still view's passes are the least of 60 frames; making is the least and
/// median of the frames making columns while flying at 10 m/s.
/// Run by hand: `cargo test -p voxear_render --test voxels measure_growth -- --ignored --nocapture`.
#[test]
#[ignore]
fn measure_growth_crops_and_areas() {
    let Ok(mut renderer) = Renderer::new_offscreen(1920, 1080, &RendererSettings::default()) else { return };
    let hills = Arc::new(without_rivers(&starter("Rolling Hills")));
    let (wood, town, fields) = (41u128, 42u128, 43u128);
    // 24 octagons 30 m across in a ring of rings round the view, of each tag in turn.
    let areas: Vec<VoxelArea> = (0..24)
        .map(|i| {
            let (ring, turn) = (20.0 + (i / 8) as f32 * 35.0, i as f32 * 0.785);
            let middle = [8.0 + ring * turn.cos(), 8.0 + ring * turn.sin()];
            let outline =
                (0..8).map(|k| k as f32 * 0.785).map(|a| [middle[0] + 15.0 * a.cos(), middle[1] + 15.0 * a.sin()]).collect();
            VoxelArea { outline, tags: vec![[wood, town, fields][i % 3]], ..VoxelArea::default() }
        })
        .collect();
    let within = |tag: u128| VoxelAreaRules { within: vec![tag], never: Vec::new() };
    let cases = ["no areas or cover", "trees kept to areas", "trees kept to areas, and cover"];
    for (case, name) in cases.iter().enumerate() {
        let mut scene = generated_view(hills.clone(), 8.0, 8.0, 2.0, 8.0);
        for volume in scene.query::<&mut VoxelVolume>() {
            volume.reach = 64.0;
            volume.trees = oaks_and_pines();
            if case >= 1 {
                volume.trees[0].areas = within(wood);
                volume.trees[1].areas = VoxelAreaRules { within: Vec::new(), never: vec![town] };
                volume.areas = Arc::new(areas.clone());
            }
            if case >= 2 {
                let mut wheat = VoxelCover::of(VoxelCoverKind::Wheat);
                wheat.areas = within(fields);
                let mut cabbages = VoxelCover::of(VoxelCoverKind::Cabbage);
                cabbages.areas = within(town);
                volume.cover = vec![wheat, cabbages, VoxelCover::of(VoxelCoverKind::MeadowGrass)];
            }
        }
        let started = std::time::Instant::now();
        renderer.render(&scene, 0.0).unwrap();
        assert!(renderer.make_voxel_volumes(&scene, std::time::Duration::from_secs(60)).unwrap());
        let window = started.elapsed().as_secs_f32();
        let mut least: std::collections::BTreeMap<String, f32> = Default::default();
        let mut frame = f32::MAX;
        for i in 0..90 {
            renderer.render(&scene, i as f32 / 60.0).unwrap();
            if i >= 30 {
                for (pass, ms) in renderer.timings() {
                    if pass.contains("oxel") {
                        let kept = least.entry(pass.clone()).or_insert(f32::MAX);
                        *kept = kept.min(*ms);
                    }
                }
                frame = frame.min(renderer.gpu_frame_ms());
            }
        }
        eprintln!("{name}: window made in {window:.2} s, {} MB", renderer.stats().voxels.bytes / 1_000_000);
        eprintln!("{name}: still view, least of 60: frame {frame:.2} ms, {least:?}");
        let mut making = Vec::new();
        for i in 0..540 {
            let camera = scene.query::<(&Camera, &mut Transform)>().into_iter().next().unwrap().1;
            camera.position.x += 10.0 / 60.0;
            renderer.render(&scene, 2.0 + i as f32 / 60.0).unwrap();
            if let Some((_, ms)) = renderer.timings().iter().find(|(pass, _)| pass == "Voxel world making") {
                making.push(*ms);
            }
        }
        making.sort_by(f32::total_cmp);
        if !making.is_empty() {
            let median = making[making.len() / 2];
            eprintln!("{name}: flying, making on {} of 540 frames: least {:.2} ms, median {median:.2} ms", making.len(), making[0]);
        }
    }
    // The CPU's check of a tree's foot against the areas: a wood's worth of rays down through them.
    let volume = VoxelVolume {
        size: Vec3::new(16.0, 48.0, 16.0),
        endless: true,
        trees: {
            let mut trees = oaks_and_pines();
            trees[0].areas = within(wood);
            trees
        },
        areas: Arc::new(areas),
        generator: Some(VoxelGenerator {
            world: hills.clone(),
            floor: hills.height_at(8.0, 8.0) - 24.0,
            at: [0.0, 0.0],
            biomes: None,
        }),
        ..VoxelVolume::default()
    };
    let bare = VoxelVolume { areas: Arc::default(), trees: oaks_and_pines(), ..volume.clone() };
    for (name, volume) in [("trees anywhere", &bare), ("trees kept to areas", &volume)] {
        let started = std::time::Instant::now();
        let mut met = 0;
        for i in 0..400 {
            let at = Vec3::new(-40.0 + (i % 20) as f32 * 5.0, 47.0, -40.0 + (i / 20) as f32 * 5.0);
            met += usize::from(voxear_render::voxel_raycast(volume, Vec3::ZERO, at, Vec3::NEG_Y, 60.0).is_some());
        }
        eprintln!("CPU, {name}: 400 rays down in {:?} ({met} met)", started.elapsed());
    }
}

/// Pictures and timings of rivers and a coast in endless volumes, at
/// 1920×1080, for comparing by eye: a river with its rivers cut and drawn
/// and one without, and a coast. Each still view's passes are the least of
/// 60 frames; a column's making is the least of the frames making the
/// window over again, each making as many columns as a frame makes at most.
/// Run by hand: `cargo test -p voxear_render --test voxels rivers_and_a_coast -- --ignored --nocapture`,
/// with `VOXEAR_TEST_OUTPUT` naming a folder for the pictures.
#[test]
#[ignore]
fn measure_rivers_and_a_coast() {
    let (w, h) = (1920, 1080);
    let Ok(mut renderer) = Renderer::new_offscreen(w, h, &RendererSettings::default()) else { return };
    let keep = |name: &str, pixels: &[u8]| {
        if let Ok(dir) = std::env::var("VOXEAR_TEST_OUTPUT") {
            let file = std::fs::File::create(std::path::Path::new(&dir).join(name)).unwrap();
            let mut encoder = png::Encoder::new(file, w, h);
            encoder.set_color(png::ColorType::Rgba);
            encoder.write_header().unwrap().write_image_data(pixels).unwrap();
        }
    };
    let hills = Arc::new(starter("Rolling Hills"));
    let ([x, z], water, bed) = river_in(&hills, 1.2);
    let islands = Arc::new(starter("Archipelago"));
    let sea = islands.sea_level();
    // A shore: ground within half a metre of the sea, with the sea 3 m deep 24 m off towards +x.
    let coast = (0..160_000)
        .map(|i| [(i % 400) as f32 * 4.0 - 800.0, (i / 400) as f32 * 4.0 - 800.0])
        .find(|&[x, z]| (islands.height_at(x, z) - sea).abs() < 0.5 && islands.height_at(x + 24.0, z) < sea - 3.0)
        .expect("a shore");
    // A waterfall in the mountains, more than 4 m high, found along X: its place, its top and its foot, and which way
    // along X its water runs on below it.
    let alpine = Arc::new(starter("Alpine"));
    let fall = {
        let (xs, zs): (Vec<f32>, Vec<f32>) =
            (0..400 * 400).map(|at| ((at % 400) as f32 * 6.0 - 1200.0, (at / 400) as f32 * 6.0 - 1200.0)).unzip();
        let (level, _) = alpine.water(&xs, &zs).unwrap();
        let wet = |at: usize| level[at] > -1000.0;
        (0..xs.len())
            .filter(|&at| wet(at) && at % 400 + 1 < 400 && wet(at + 1))
            .find_map(|at| {
                let line: (Vec<f32>, Vec<f32>) = (0..=12).map(|k| (xs[at] + k as f32 * 0.5, zs[at])).unzip();
                let (top, falls) = alpine.water(&line.0, &line.1).unwrap();
                let k = (0..line.0.len()).find(|&k| falls[k] > 4.0)?;
                let (near, _) = alpine.water(&[line.0[k] - 3.0, line.0[k] + 3.0], &[line.1[k]; 2]).unwrap();
                Some((line.0[k], line.1[k], top[k], top[k] - falls[k], if near[1] < near[0] { 1.0 } else { -1.0 }))
            })
            .expect("a waterfall")
    };
    let which = std::env::var("RIVER_CASES").unwrap_or_else(|_| "river,bare,trees,coast".into());
    for case in which.split(',') {
        let mut scene = match case {
            "coast" => {
                // From 3 m over the sea at the shore, looking out across it.
                let mut scene = generated_view(
                    islands.clone(),
                    coast[0] - 6.0,
                    coast[1],
                    sea - islands.height_at(coast[0] - 6.0, coast[1]) + 3.0,
                    12.0,
                );
                // Its sea is the generator's, at its sea level.
                let camera = scene.query::<(&Camera, &mut Transform)>().into_iter().next().unwrap().1;
                camera.rotation =
                    Quat::from_rotation_y(std::f32::consts::FRAC_PI_2) * Quat::from_rotation_x(12f32.to_radians());
                scene
            }
            "falls" => {
                // From 18 m downstream at 3 m over its pool, looking back up at it.
                let (fx, fz, top, foot, down) = fall;
                let x = fx + down * 18.0;
                eprintln!("falls at {fx} {fz}: from {top:.1} to {foot:.1}");
                let mut scene = generated_view(alpine.clone(), x, fz, foot + 3.0 - alpine.height_at(x, fz), -8.0);
                let camera = scene.query::<(&Camera, &mut Transform)>().into_iter().next().unwrap().1;
                let turn = if down > 0.0 { -std::f32::consts::FRAC_PI_2 } else { std::f32::consts::FRAC_PI_2 };
                camera.rotation = Quat::from_rotation_y(turn) * Quat::from_rotation_x(-8f32.to_radians());
                scene
            }
            "falls-side" => {
                // From 12 m off to its side and downstream, 4 m over its pool, looking at its middle.
                let (fx, fz, top, foot, down) = fall;
                let (x, z) = (fx + down * 9.0, fz + 9.0);
                let mut scene = generated_view(alpine.clone(), x, z, 0.0, 0.0);
                let floor =
                    scene.query_ref::<&VoxelVolume>().into_iter().next().unwrap().generator.as_ref().unwrap().floor;
                let eye = Vec3::new(x, foot + 4.0 - floor, z);
                let to = Vec3::new(fx, (top + foot) * 0.5 - floor, fz) - eye;
                let camera = scene.query::<(&Camera, &mut Transform)>().into_iter().next().unwrap().1;
                camera.position = eye;
                camera.rotation =
                    Quat::from_rotation_y(to.x.atan2(to.z)) * Quat::from_rotation_x((-to.y).atan2(to.x.hypot(to.z)));
                scene
            }
            // From 6 m over the river's water, looking 35° down.
            _ => generated_view(hills.clone(), x, z, water - bed + 6.0, 35.0),
        };
        for volume in scene.query::<&mut VoxelVolume>() {
            volume.reach = 64.0;
            if case == "bare" {
                volume.generator.as_mut().unwrap().world = Arc::new(hills.without_rivers());
            }
            if case == "trees" {
                volume.trees = oaks_and_pines();
            }
            // `RIVER_WATER=smooth` draws the rivers' water smooth.
            if std::env::var("RIVER_WATER").is_ok_and(|look| look == "smooth") {
                volume.water = voxear_render::VoxelWaterLook::Smooth;
            }
        }
        let started = std::time::Instant::now();
        renderer.render(&scene, 0.0).unwrap();
        assert!(renderer.make_voxel_volumes(&scene, std::time::Duration::from_secs(120)).unwrap());
        let window = started.elapsed().as_secs_f32();
        let mut least: std::collections::BTreeMap<String, f32> = Default::default();
        let mut frame = f32::MAX;
        for i in 0..90 {
            renderer.render(&scene, i as f32 / 60.0).unwrap();
            if i >= 30 {
                for (pass, ms) in renderer.timings() {
                    if pass.contains("oxel") || pass.contains("Water") || pass.contains("Sea floor") {
                        let kept = least.entry(pass.clone()).or_insert(f32::MAX);
                        *kept = kept.min(*ms);
                    }
                }
                frame = frame.min(renderer.gpu_frame_ms());
            }
        }
        keep(&format!("{case}.png"), &renderer.read_pixels().unwrap().2);
        let stats = renderer.stats().voxels;
        eprintln!(
            "{case}: window made in {window:.2} s, {} MB, {} squares of water",
            stats.bytes / 1_000_000,
            stats.water_squares
        );
        eprintln!("{case}: still view, least of 60: frame {frame:.2} ms, {least:?}");
        // The window made over again, as a changed floor makes it: each frame's making over its columns.
        for volume in scene.query::<&mut VoxelVolume>() {
            volume.generator.as_mut().unwrap().floor += 1e-3;
        }
        let mut each = Vec::new();
        let mut columns = Vec::new();
        for i in 0..200 {
            renderer.render(&scene, 2.0 + i as f32 / 60.0).unwrap();
            columns.push(renderer.stats().voxels.columns_made);
            if let Some((_, ms)) = renderer.timings().iter().find(|(pass, _)| pass == "Voxel world making") {
                each.push(*ms);
            }
            if !renderer.voxel_volumes_making() && i > 10 {
                break;
            }
        }
        let most = columns.iter().copied().max().unwrap_or(1).max(1);
        // Only the frames well inside the run, where every frame made as many columns as it may.
        let full = columns.iter().filter(|&&c| c == most).count();
        let mut kept: Vec<f32> = each.iter().skip(4).take(full.saturating_sub(8)).copied().collect();
        kept.sort_by(f32::total_cmp);
        if !kept.is_empty() {
            eprintln!(
                "{case}: making again, {} frames of {most} columns: a column least {:.3} ms, median {:.3} ms",
                kept.len(),
                kept[0] / most as f32,
                kept[kept.len() / 2] / most as f32
            );
        }
    }
}

/// A volume's generator changed under it, as dragging a field in the
/// Inspector does, makes its ground again in the buffers it has: what it
/// shows then is what a volume made with that generator from the first
/// shows.
#[test]
fn an_endless_volume_given_another_generator_shows_its_ground() {
    let Some(mut changing) = renderer() else { return };
    let plains = Arc::new(starter("Battlefield Plains"));
    let mut scene = generated_view(Arc::new(starter("Rolling Hills")), 8.0, 8.0, 3.0, 12.0);
    render(&mut changing, &scene, 3);
    let bytes = changing.stats().voxels.bytes;
    let wanted = generated_view(plains, 8.0, 8.0, 3.0, 12.0);
    let generator = wanted.query_ref::<&VoxelVolume>().into_iter().next().unwrap().generator.clone();
    let camera = *wanted.query_ref::<(&Camera, &Transform)>().into_iter().next().unwrap().1;
    scene.query::<&mut VoxelVolume>().into_iter().next().unwrap().generator = generator;
    *scene.query::<(&Camera, &mut Transform)>().into_iter().next().unwrap().1 = camera;
    let changed = render(&mut changing, &scene, 3);
    assert_eq!(changing.stats().voxels.bytes, bytes, "the same buffers");
    drop(changing);
    let Some(mut fresh) = renderer() else { return };
    let made = render(&mut fresh, &wanted, 3);
    keep_image("generator changed.png", &changed);
    keep_image("generator from the first.png", &made);
    let differ = (0..HEIGHT)
        .flat_map(|y| (0..WIDTH).map(move |x| (x, y)))
        .filter(|&(x, y)| {
            let (a, b) = (rgb_at(&changed, x, y), rgb_at(&made, x, y));
            (0..3).any(|i| (a[i] - b[i]).abs() > 8)
        })
        .count();
    // A renderer that has drawn more frames draws a few blades of grass a little otherwise, 0.7% of the pixels here;
    // a column left over from the hills is ground at another height.
    assert!(differ * 100 < (WIDTH * HEIGHT) as usize, "{differ} pixels differ from the volume made with it");
}

/// Oaks and pines of blocks, as a world of blocks grows them.
fn oaks_and_pines() -> Vec<VoxelTrees> {
    let oak = PlantDef { height: [8.0, 12.0], crown_width: [7.0, 10.0], ..PlantDef::default() };
    let pine = PlantDef {
        kind: PlantKind::Conifer,
        height: [12.0, 17.0],
        trunk: 1.0,
        crown_width: [5.0, 7.0],
        crown_height: [9.0, 13.0],
        ..PlantDef::default()
    };
    vec![
        VoxelTrees { plant: Arc::new(oak), per_hectare: 60.0, wood: [104, 78, 56], leaves: [70, 128, 46], areas: Default::default() },
        VoxelTrees { plant: Arc::new(pine), per_hectare: 40.0, wood: [92, 64, 44], leaves: [38, 92, 52], areas: Default::default() },
    ]
}

#[test]
fn an_endless_volume_grows_trees_where_its_ground_grows_grass() {
    let Some(mut renderer) = renderer() else { return };
    let hills = Arc::new(without_rivers(&starter("Rolling Hills")));
    let mut scene = generated_view(hills.clone(), 8.0, 8.0, 16.0, 16.0);
    let bare = render(&mut renderer, &scene, 3);
    scene.query::<&mut VoxelVolume>().into_iter().next().unwrap().trees = oaks_and_pines();
    let treed = render(&mut renderer, &scene, 3);
    keep_image("trees across the hills.png", &treed);
    let differ = (0..HEIGHT)
        .step_by(4)
        .flat_map(|y| (0..WIDTH).step_by(4).map(move |x| (x, y)))
        .filter(|&(x, y)| {
            let (a, b) = (rgb_at(&bare, x, y), rgb_at(&treed, x, y));
            (0..3).any(|i| (a[i] - b[i]).abs() > 30)
        })
        .count();
    assert!(differ * 10 > 14400, "trees change the view: {differ} of 14400 differ");
    // From above, a wood seen from 30 m.
    let pixels = render(&mut renderer, &with_trees(generated_view(hills, 8.0, 8.0, 30.0, 60.0)), 3);
    keep_image("trees from above.png", &pixels);
    // On the volume's own ground, with no generator, and on mountains with overhangs and caves.
    let mut own = with_trees(generated_view(Arc::new(starter("Rolling Hills")), 8.0, 8.0, 20.0, 30.0));
    own.query::<&mut VoxelVolume>().into_iter().next().unwrap().generator = None;
    let pixels = render(&mut renderer, &own, 3);
    keep_image("trees on its own ground.png", &pixels);
    let pixels = render(&mut renderer, &with_trees(generated_view(Arc::new(caved_alpine()), 8.0, 8.0, 20.0, 30.0)), 3);
    keep_image("trees with caves.png", &pixels);
}

#[test]
fn an_endless_volumes_leaves_and_grass_move_in_the_wind() {
    let Some(mut renderer) = renderer() else { return };
    let hills = Arc::new(without_rivers(&starter("Rolling Hills")));
    // The view across the trees, at two moments a fifth of a second apart, in a breeze and in still air.
    let mut moments = |strength: f32| {
        let mut scene = with_trees(generated_view(hills.clone(), 8.0, 8.0, 16.0, 16.0));
        scene.spawn((WindZone { strength, ..WindZone::default() }, Transform::default()));
        render(&mut renderer, &scene, 0);
        [2.0, 2.2].map(|time| {
            renderer.render(&scene, time).expect("frame renders");
            renderer.read_pixels().expect("pixels").2
        })
    };
    let differ = |[a, b]: &[Vec<u8>; 2]| {
        (0..HEIGHT)
            .flat_map(|y| (0..WIDTH).map(move |x| (x, y)))
            .filter(|&(x, y)| {
                let (a, b) = (rgb_at(a, x, y), rgb_at(b, x, y));
                (0..3).any(|i| (a[i] - b[i]).abs() > 12)
            })
            .count()
    };
    let breeze = moments(2.0);
    keep_image("wind a.png", &breeze[0]);
    keep_image("wind b.png", &breeze[1]);
    let still = moments(0.0);
    let (moving, resting) = (differ(&breeze), differ(&still));
    eprintln!("{moving} pixels change in a breeze, {resting} in still air");
    assert!(moving > 2000, "leaves and grass move in the wind: {moving} pixels change");
    assert!(resting * 20 < moving, "and keep still without it: {resting} pixels change");
}

#[test]
fn an_endless_volumes_edits_carve_its_ground_and_fill_it() {
    let Some(mut renderer) = renderer() else { return };
    let hills = Arc::new(without_rivers(&starter("Rolling Hills")));
    // Straight down from 14 m over the hills, where their ground is 24 m up the volume.
    let mut scene = generated_view(hills, 8.0, 8.0, 14.0, 90.0);
    let bare = render(&mut renderer, &scene, 3);
    let edits = vec![
        VoxelEdit::ball(Vec3::new(5.0, 24.0, 8.0), 2.0, None),
        VoxelEdit::ball(Vec3::new(11.0, 24.0, 8.0), 1.5, Some(VoxelMaterial::Rock)),
        // A ball carved into the rock just filled, later, takes a bite out of it.
        VoxelEdit::ball(Vec3::new(12.5, 25.0, 8.0), 0.8, None),
    ];
    scene.query::<&mut VoxelVolume>().into_iter().next().unwrap().edits = VoxelEdits::from(edits);
    let edited = render(&mut renderer, &scene, 3);
    keep_image("edits from above.png", &edited);
    // Averaged over a few pixels round a point of the ground, as the camera sees it straight down.
    let around = |pixels: &[u8], x: f32, z: f32| {
        let (px, py) = from_above(14.0, x, z);
        let mut sum = [0; 3];
        for dy in 0..5 {
            for dx in 0..5 {
                let c = rgb_at(pixels, px + dx - 2, py + dy - 2);
                (0..3).for_each(|i| sum[i] += c[i]);
            }
        }
        sum.map(|v| v / 25)
    };
    // Into the pit: its floor and walls, the dirt under the grass, brown, not the grass's green.
    let (grass, pit) = (around(&bare, 5.0, 8.0), around(&edited, 5.0, 8.0));
    assert!(grass[1] > grass[0] + 20, "grass before: {grass:?}");
    assert!(pit[0] > pit[1] && pit[1] < grass[1] - 15, "the pit: {pit:?} against {grass:?}");
    // The rock filled over the ground: grey.
    let [r, g, b] = around(&edited, 10.5, 8.0);
    assert!((r - g).abs() < 20 && (g - b).abs() < 20 && r > 50, "rock: {r} {g} {b}");
    // Untouched ground away from both stays as it was, but for its grass swaying in the fair day's wind.
    let (before, after) = (around(&bare, 8.0, 3.0), around(&edited, 8.0, 3.0));
    assert!((0..3).all(|i| (before[i] - after[i]).abs() < 12), "the ground between: {after:?} against {before:?}");
    // The same through a generator's Volume, its overhangs and caves: a shaft of balls carved down into the
    // mountains shows, wherever their ground is under the camera.
    let mut scene = generated_view(Arc::new(caved_alpine()), 8.0, 8.0, 14.0, 90.0);
    let bare = render(&mut renderer, &scene, 3);
    let shaft = (0..8).map(|i| VoxelEdit::ball(Vec3::new(8.0, 20.0 + 2.0 * i as f32, 8.0), 2.5, None));
    scene.query::<&mut VoxelVolume>().into_iter().next().unwrap().edits = shaft.collect();
    let edited = render(&mut renderer, &scene, 3);
    keep_image("edits in the mountains.png", &edited);
    let (before, after) = (around(&bare, 8.0, 8.0), around(&edited, 8.0, 8.0));
    assert!(
        (0..3).map(|i| (before[i] - after[i]).abs()).sum::<i32>() > 30,
        "a pit in the mountains: {after:?} against {before:?}"
    );
}

#[test]
fn an_endless_volume_prints_a_voxel_print_turned_where_it_is_placed_and_a_carve_finds_it_solid() {
    let Some(mut renderer) = renderer() else { return };
    let hills = Arc::new(without_rivers(&starter("Rolling Hills")));
    let mut scene = generated_view(hills, 8.0, 8.0, 14.0, 90.0);
    let volume = scene.query::<&VoxelVolume>().into_iter().next().unwrap().clone();
    let ground = voxear_render::voxel_raycast(&volume, Vec3::ZERO, Vec3::new(8.0, 40.0, 8.0), -Vec3::Y, 100.0)
        .expect("the ground");
    // A crate 2 m long, a metre wide and tall, red with a white lid, its origin at the middle of its foot.
    let palette = vec![[200, 40, 30, 255], [235, 235, 235, 255]];
    let settings = VoxelPrintSettings::default();
    let print = VoxelPrint::from_voxels([32, 16, 16], 16, Vec3::new(16.0, 0.0, 8.0), palette, settings, |c| {
        if c[1] == 15 { 2 } else { 1 }
    });
    let print = Arc::new(print);
    let turned = Quat::from_rotation_y(30f32.to_radians());
    let crate_at = VoxelEdit::printed(print.clone(), ground.point, turned);
    scene.query::<&mut VoxelVolume>().into_iter().next().unwrap().edits = VoxelEdits::from(vec![crate_at.clone()]);
    let printed = render(&mut renderer, &scene, 3);
    keep_image("print from above.png", &printed);
    let around = |pixels: &[u8], x: f32, z: f32| {
        let (px, py) = from_above(14.0, x, z);
        let mut sum = [0; 3];
        for dy in 0..3 {
            for dx in 0..3 {
                let c = rgb_at(pixels, px + dx - 1, py + dy - 1);
                (0..3).for_each(|i| sum[i] += c[i]);
            }
        }
        sum.map(|v| v / 9)
    };
    // Its white lid over its foot, and along its length as it is turned: 0.8 m along its X.
    let along = turned * Vec3::X;
    for (name, at) in [("middle", Vec3::new(8.0, 0.0, 8.0)), ("along", Vec3::new(8.0, 0.0, 8.0) + along * 0.8)] {
        let [r, g, b] = around(&printed, at.x, at.z);
        assert!(r > 120 && (r - g).abs() < 30 && (g - b).abs() < 30, "the lid at its {name}: {r} {g} {b}");
    }
    // Across it, 0.8 m along its Z, is past its side: the ground, not the lid.
    let past = Vec3::new(8.0, 0.0, 8.0) + (turned * Vec3::Z) * 0.8;
    let [r, g, b] = around(&printed, past.x, past.z);
    assert!(!(r > 120 && (r - g).abs() < 30 && (g - b).abs() < 30), "past its side: {r} {g} {b}");
    // The CPU's ray meets its lid, a metre over the ground.
    let edited = scene.query::<&VoxelVolume>().into_iter().next().unwrap().clone();
    let lid = voxear_render::voxel_raycast(&edited, Vec3::ZERO, Vec3::new(8.0, 40.0, 8.0), -Vec3::Y, 100.0)
        .expect("the lid");
    assert!((lid.point.y - (ground.point.y + 1.0)).abs() < 0.07, "{lid:?} over {ground:?}");
    // A ball carved into its lid, later, finds it solid inside: red, not the ground's colours, and not hollow.
    let pit = VoxelEdit::ball(ground.point + Vec3::Y * 1.0, 0.4, None);
    scene.query::<&mut VoxelVolume>().into_iter().next().unwrap().edits = VoxelEdits::from(vec![crate_at, pit]);
    let carved = render(&mut renderer, &scene, 3);
    keep_image("print carved from above.png", &carved);
    // Its inside lies in the pit's shadow, a dark red: red well over green and blue, as no dirt or grass is.
    let [r, g, b] = around(&carved, 8.0, 8.0);
    assert!(r > 20 && r > 3 * g.max(b), "inside the crate: {r} {g} {b}");
}

#[test]
fn no_tree_grass_or_flower_grows_where_a_voxel_print_stands() {
    let Some(mut renderer) = renderer() else { return };
    let hills = Arc::new(without_rivers(&starter("Rolling Hills")));
    let view = || generated_view(hills.clone(), 8.0, 8.0, 30.0, 90.0);
    let volume = view().query::<&VoxelVolume>().into_iter().next().unwrap().clone();
    let ground = voxear_render::voxel_raycast(&volume, Vec3::ZERO, Vec3::new(8.0, 60.0, 8.0), -Vec3::Y, 100.0)
        .expect("the ground");
    // An open-topped box 14 m a side and 3 m tall, its floor and walls a voxel thick, its foot's middle on the ground.
    let palette = vec![[90, 90, 200, 255]];
    let print =
        VoxelPrint::from_voxels([224, 48, 224], 16, Vec3::new(112.0, 0.0, 112.0), palette, Default::default(), |c| {
            u8::from(c[1] == 0 || c[0] == 0 || c[2] == 0 || c[0] == 223 || c[2] == 223)
        });
    let boxed = VoxelEdits::from(vec![VoxelEdit::printed(Arc::new(print), ground.point, Quat::IDENTITY)]);
    // The view straight down over the wood at two moments in a breeze, with the box and without it.
    let mut moments = |edits: VoxelEdits| {
        let mut scene = with_trees(view());
        scene.query::<&mut VoxelVolume>().into_iter().next().unwrap().edits = edits;
        scene.spawn((WindZone { strength: 2.0, ..WindZone::default() }, Transform::default()));
        render(&mut renderer, &scene, 0);
        [2.0, 2.2].map(|time| {
            renderer.render(&scene, time).expect("frame renders");
            renderer.read_pixels().expect("pixels").2
        })
    };
    let open = moments(VoxelEdits::new());
    let inside = moments(boxed);
    keep_image("wood from above.png", &open[0]);
    keep_image("wood boxed from above.png", &inside[0]);
    // Within the box, 4 m in from its walls, as far as crowns outside it lean over them.
    let (low, high) = (from_above(30.0, 4.0, 12.0), from_above(30.0, 12.0, 4.0));
    let changing = |[a, b]: &[Vec<u8>; 2]| {
        (low.1..high.1)
            .flat_map(|y| (low.0..high.0).map(move |x| (x, y)))
            .filter(|&(x, y)| (0..3).any(|i| (rgb_at(a, x, y)[i] - rgb_at(b, x, y)[i]).abs() > 12))
            .count()
    };
    let area = ((high.0 - low.0) * (high.1 - low.1)) as usize;
    let (moving, still) = (changing(&open), changing(&inside));
    eprintln!("in the box's middle, of {area} pixels: {moving} move without it, {still} with it");
    // Grass sways and leaves too: in the box, only the ground's top risen over its floor, which keeps still.
    assert!(moving * 10 > area, "the wood and its grass are there: {moving} pixels move");
    assert!(still * 100 < area, "nothing grows in the box: {still} of {area} pixels change");
}

#[test]
fn a_ray_worked_out_on_the_cpu_meets_the_ground_the_gpu_draws() {
    let Some(mut renderer) = renderer() else { return };
    for (name, world) in [("hills", without_rivers(&starter("Rolling Hills"))), ("mountains", caved_alpine())] {
        // Looking down the slope from 6 m up, through the middle of the picture.
        let mut scene = generated_view(Arc::new(world), 8.0, 8.0, 6.0, 35.0);
        let bare = render(&mut renderer, &scene, 3);
        let (camera, volume) = {
            let camera = scene.query::<(&Camera, &Transform)>().into_iter().next().unwrap().1.clone();
            (camera, scene.query::<&VoxelVolume>().into_iter().next().unwrap().clone())
        };
        let forward = camera.rotation * Vec3::Z;
        let started = std::time::Instant::now();
        let hit =
            voxear_render::voxel_raycast(&volume, Vec3::ZERO, camera.position, forward, 500.0).expect("the ground");
        let took = started.elapsed();
        eprintln!("{name}: met at {:.2} m, {:?}, in {took:?}", hit.distance, hit.normal);
        // A small ball carved there opens a pit in the middle of the picture.
        let pit = VoxelEdit::ball(hit.point, 0.8, None);
        scene.query::<&mut VoxelVolume>().into_iter().next().unwrap().edits = VoxelEdits::from(vec![pit]);
        let carved = render(&mut renderer, &scene, 3);
        keep_image(&format!("ray into the {name}.png"), &carved);
        let changed = (0..9)
            .flat_map(|dy| (0..9).map(move |dx| (WIDTH / 2 + dx - 4, HEIGHT / 2 + dy - 4)))
            .filter(|&(x, y)| (0..3).any(|i| (rgb_at(&bare, x, y)[i] - rgb_at(&carved, x, y)[i]).abs() > 25))
            .count();
        assert!(changed > 25, "{name}: the pit where the ray met the ground changes {changed} of 81 pixels");
        assert!(took.as_millis() < 50, "{name}: a ray takes {took:?}");
    }
}

/// How a wood of red leaves and blue wood, seen straight down from 20 m,
/// is drawn on the GPU and found on the CPU, a pixel in twelve each way:
/// each pixel's place on screen, whether the GPU drew a tree there and
/// whether the CPU's ray met one. With `dark_trees`, a pixel too dark to
/// tell is the inside of a crown, as it is in a wood; else it is left out,
/// as where the trees' shade falls on open grass.
fn trees_seen(
    renderer: &mut Renderer,
    mut trees: Vec<VoxelTrees>,
    areas: Vec<VoxelArea>,
    dark_trees: bool,
    name: &str,
) -> Vec<((u32, u32), bool, bool)> {
    for kind in &mut trees {
        (kind.wood, kind.leaves) = ([40, 40, 230], [230, 40, 40]);
    }
    let hills = Arc::new(without_rivers(&starter("Rolling Hills")));
    let mut scene = generated_view(hills, 8.0, 8.0, 20.0, 90.0);
    {
        let mut volumes = scene.query::<&mut VoxelVolume>();
        let volume = volumes.into_iter().next().unwrap();
        (volume.trees, volume.areas) = (trees, Arc::new(areas));
        // No red flowers to be taken for leaves.
        volume.ground.as_mut().unwrap().flowers = 0.0;
    }
    scene.spawn((WindZone { strength: 0.0, ..WindZone::default() }, Transform::default()));
    let pixels = render(renderer, &scene, 3);
    keep_image(name, &pixels);
    let (camera, place) = scene.query::<(&Camera, &Transform)>().into_iter().next().map(|(c, t)| (c.clone(), t.clone())).unwrap();
    let volume = scene.query::<&VoxelVolume>().into_iter().next().unwrap().clone();
    let bare = VoxelVolume { trees: Vec::new(), ..volume.clone() };
    let aspect = WIDTH as f32 / HEIGHT as f32;
    let tan = (camera.fov_y_for(aspect) * 0.5).tan();
    let (forward, up) = (place.rotation * Vec3::Z, place.rotation * Vec3::Y);
    let right = up.cross(forward);
    let mut seen = Vec::new();
    for py in (6..HEIGHT).step_by(12) {
        for px in (6..WIDTH).step_by(12) {
            let x = ((px as f32 + 0.5) / WIDTH as f32 * 2.0 - 1.0) * tan * aspect;
            let y = (1.0 - (py as f32 + 0.5) / HEIGHT as f32 * 2.0) * tan;
            let d = (forward + right * x + up * y).normalize();
            let ray = |volume: &VoxelVolume| voxear_render::voxel_raycast(volume, Vec3::ZERO, place.position, d, 200.0);
            let (Some(hit), Some(ground)) = (ray(&volume), ray(&bare)) else { continue };
            let cpu = hit.distance < ground.distance - 0.1;
            // Red leaves and blue wood, lit or in shadow: most of the pixel's light red, or blue. Inside the crowns
            // the shade is black, which the ground in the sun never is.
            let [r, g, b] = rgb_at(&pixels, px, py).map(|c| c as f32);
            let sum = (r + g + b).max(1.0);
            if sum <= 30.0 && !dark_trees {
                continue;
            }
            let gpu = sum <= 6.0 || r / sum > 0.5 || b / sum > 0.5;
            seen.push(((px, py), gpu, cpu));
        }
    }
    seen
}

#[test]
fn the_cpus_trees_stand_where_the_gpu_draws_them() {
    let Some(mut renderer) = renderer() else { return };
    let started = std::time::Instant::now();
    let seen = trees_seen(&mut renderer, oaks_and_pines(), Vec::new(), true, "cpu trees from above.png");
    let all = seen.len();
    let agree = seen.iter().filter(|(_, gpu, cpu)| gpu == cpu).count();
    let gpu_trees = seen.iter().filter(|(_, gpu, _)| *gpu).count();
    let cpu_trees = seen.iter().filter(|(_, _, cpu)| *cpu).count();
    eprintln!("{agree} of {all} agree; trees at {gpu_trees} on the GPU, {cpu_trees} on the CPU, in {:?}", started.elapsed());
    assert!(gpu_trees * 4 > all, "the wood covers the view: {gpu_trees} of {all}");
    assert!(agree * 100 >= all * 95, "the CPU's trees are the GPU's: {agree} of {all} agree");
}

/// A square World Area with tag `tag`, from `low` to `high` along X and Z.
fn square_area(tag: u128, low: [f32; 2], high: [f32; 2]) -> VoxelArea {
    let outline = vec![[low[0], low[1]], [high[0], low[1]], [high[0], high[1]], [low[0], high[1]]];
    VoxelArea { outline, tags: vec![tag], ..VoxelArea::default() }
}

#[test]
fn trees_kept_within_a_world_area_grow_only_there_on_the_gpu_and_the_cpu() {
    let Some(mut renderer) = renderer() else { return };
    // The wood's tag holds the west of the view, X under 8 m; a town's, which pines keep out of, its south-west.
    let (wood, town) = (41u128, 42u128);
    let mut trees = oaks_and_pines();
    trees[0].areas = VoxelAreaRules { within: vec![wood], never: Vec::new() };
    trees[1].areas = VoxelAreaRules { within: vec![wood], never: vec![town] };
    let areas = vec![square_area(wood, [-200.0, -200.0], [8.0, 200.0]), square_area(town, [-200.0, -200.0], [8.0, 8.0])];
    let seen = trees_seen(&mut renderer, trees, areas, false, "trees within an area.png");
    let all = seen.len();
    let agree = seen.iter().filter(|(_, gpu, cpu)| gpu == cpu).count();
    let side = |west: bool| seen.iter().filter(move |((px, _), ..)| if west { *px < WIDTH * 3 / 10 } else { *px > WIDTH * 7 / 10 });
    let (west, east) = (side(true).filter(|(_, gpu, _)| *gpu).count(), side(false).filter(|(_, gpu, _)| *gpu).count());
    let cpu_east = side(false).filter(|(_, _, cpu)| *cpu).count();
    eprintln!("{agree} of {all} agree; trees at {west} in the west, {east} in the east ({cpu_east} on the CPU)");
    assert!(agree * 100 >= all * 95, "the CPU's trees are the GPU's: {agree} of {all} agree");
    assert!(west * 4 > side(true).count(), "a wood in the west: {west} of {}", side(true).count());
    assert_eq!((east, cpu_east), (0, 0), "no tree in the east");
}

#[test]
fn crops_grow_in_rows_on_their_ground_within_their_fields_and_meadow_grass_round_them() {
    let Some(mut renderer) = renderer() else { return };
    let fields = 51u128;
    let wheat = VoxelCover {
        areas: VoxelAreaRules { within: vec![fields], never: Vec::new() },
        ..VoxelCover::of(VoxelCoverKind::Wheat)
    };
    let cabbages = VoxelCover::of(VoxelCoverKind::Cabbage);
    let meadow = VoxelCover::of(VoxelCoverKind::MeadowGrass);
    let hills = Arc::new(without_rivers(&starter("Rolling Hills")));
    // Straight down from 6 m: the field to the west of X 8 m, and cabbages in the north-east.
    let mut scene = generated_view(hills, 8.0, 8.0, 6.0, 90.0);
    scene.spawn((WindZone { strength: 0.0, ..WindZone::default() }, Transform::default()));
    let bare = render(&mut renderer, &scene, 3);
    {
        let mut volumes = scene.query::<&mut VoxelVolume>();
        let volume = volumes.into_iter().next().unwrap();
        let mut cabbage_rows = cabbages.clone();
        cabbage_rows.areas = VoxelAreaRules { within: vec![fields + 1], never: Vec::new() };
        volume.cover = vec![wheat, cabbage_rows, meadow];
        volume.areas = Arc::new(vec![
            square_area(fields, [-200.0, -200.0], [8.0, 200.0]),
            square_area(fields + 1, [8.0, 8.0], [200.0, 200.0]),
        ]);
    }
    let started = std::time::Instant::now();
    let grown = render(&mut renderer, &scene, 3);
    eprintln!("grown in {:?}", started.elapsed());
    keep_image("crops from above.png", &grown);
    keep_image("crops bare.png", &bare);
    let count = |pixels: &[u8], xs: std::ops::Range<u32>, ys: std::ops::Range<u32>, test: &dyn Fn([i32; 3]) -> bool| {
        let (mut found, mut all) = (0, 0);
        for y in ys.step_by(3) {
            for x in xs.clone().step_by(3) {
                found += usize::from(test(rgb_at(pixels, x, y)));
                all += 1;
            }
        }
        (found, all)
    };
    // Straw and golden ears in the west, warm and not green; the bare ground there was grass.
    let straw = |[r, g, b]: [i32; 3]| r > b + 30 && r >= g - 4;
    let (west, west_all) = count(&grown, 20..WIDTH * 3 / 10, 20..HEIGHT - 20, &straw);
    let (before, _) = count(&bare, 20..WIDTH * 3 / 10, 20..HEIGHT - 20, &straw);
    eprintln!("straw: {west} of {west_all} in the field, {before} before");
    assert!(west * 3 > west_all && before * 20 < west_all, "a wheat field in the west: {west} of {west_all}, {before} before");
    // The meadow's grass in the south-east, still green, with seed heads changing it from the bare ground's.
    let green = |[r, g, b]: [i32; 3]| g > r + 4 && g > b + 4;
    let (south_east, se_all) = count(&grown, WIDTH * 7 / 10..WIDTH - 20, HEIGHT * 6 / 10..HEIGHT - 20, &green);
    assert!(south_east * 2 > se_all, "meadow grass in the south-east: {south_east} of {se_all} green");
    let changed = (0..HEIGHT).step_by(6).flat_map(|y| (WIDTH * 7 / 10..WIDTH).step_by(6).map(move |x| (x, y)));
    let changed = changed.filter(|&(x, y)| (0..3).any(|i| (rgb_at(&grown, x, y)[i] - rgb_at(&bare, x, y)[i]).abs() > 20)).count();
    assert!(changed > 100, "the meadow and the cabbages change the east: {changed} pixels");
    // At eye height across the field's edge, for looking at.
    let crops = scene.query::<&VoxelVolume>().into_iter().next().unwrap().clone();
    let mut across = generated_view(crops.generator.as_ref().unwrap().world.clone(), 8.0, 2.0, 0.0, 12.0);
    let ground = voxear_render::voxel_ground_at(&crops, 8.0, 2.0).map_or(24.0, |(height, _)| height);
    {
        let mut cameras = across.query::<(&Camera, &mut Transform)>();
        let (_, place) = cameras.into_iter().next().unwrap();
        place.position.y = ground + 1.7;
    }
    let mut volumes = across.query::<&mut VoxelVolume>();
    *volumes.into_iter().next().unwrap() = crops;
    let pixels = render(&mut renderer, &across, 3);
    keep_image("crops across.png", &pixels);
}

fn with_trees(mut scene: World) -> World {
    scene.query::<&mut VoxelVolume>().into_iter().next().unwrap().trees = oaks_and_pines();
    scene
}

/// Alpine without its rivers, with a world of blocks' own overhangs, tunnels
/// and chambers wired into its Volume, open to the surface. Its network of
/// great halls is taken out, as the GPU leaves them out.
fn caved_alpine() -> WorldGen {
    let world = without_rivers(&starter("Alpine"));
    let mut graph = world.graph().clone();
    assert!(graph.add_voxels(OwnVoxels { overhangs: 4.0, caves: 0.8, roof: 0.0 }, false));
    let halls: Vec<_> =
        graph.nodes.iter().filter(|node| matches!(node.kind, NodeKind::CaveNetwork(_))).map(|node| node.id).collect();
    for node in halls {
        graph.remove(node);
    }
    WorldGen::new(world.seed(), world.scale(), world.sea_level(), graph)
}

#[test]
fn a_generators_overhangs_and_caves_on_the_gpu_are_the_cpus() {
    let Some(renderer) = renderer() else { return };
    let world = caved_alpine();
    let program = world.gpu_program().expect("it runs on the GPU");
    assert!(program.volume.is_some(), "its Volume runs on the GPU: {:?}", program.left_out);
    // Cells a sixteenth of a metre across, round the ground of columns over the mountains: from 8 m under it to
    // 5 m over, where the overhangs and tunnels are.
    let size = 1.0 / 16.0;
    let mut places = Vec::new();
    for column in 0..1024 {
        let (x, z) = ((column % 32) as f32 * 61.7 - 900.0, (column / 32) as f32 * 59.3 - 800.0);
        let ground = world.height_at(x, z);
        for step in 0..27 {
            places.push([x, ground - 8.0 + step as f32 * 0.5 + 0.03125, z]);
        }
    }
    let made = renderer.generated_on_gpu(&world, &places, size).expect("the generator runs on the GPU");
    let volume = world.volume().expect("a Volume");
    let xs: Vec<f32> = places.iter().map(|p| p[0]).collect();
    let ys: Vec<f32> = places.iter().map(|p| p[1]).collect();
    let zs: Vec<f32> = places.iter().map(|p| p[2]).collect();
    let mut heights = vec![0.0; places.len()];
    world.heights(&xs, &zs, &mut heights);
    let carried = volume.carried(&xs, &zs, &heights);
    let rows: Vec<&[f32]> = carried.rows().iter().map(Vec::as_slice).collect();
    let (mut density, mut ground) = (vec![0.0; places.len()], vec![0.0; places.len()]);
    let cells = Cells { x: &xs, y: &ys, z: &zs, carried: &rows, size };
    volume.densities(cells, false, &mut density, &mut ground);
    let (mut sides, mut near, mut close, mut solid, mut hollowed) = (0, 0, 0, 0, 0);
    for (at, gpu) in made.iter().enumerate() {
        let cpu = density[at];
        sides += usize::from((gpu[4] > 0.0) == (cpu > 0.0));
        if cpu.abs() < 2.0 {
            near += 1;
            close += usize::from((gpu[4] - cpu).abs() < 0.01);
        }
        solid += usize::from(cpu > 0.0);
        // Open air under the ground's height: a tunnel, a chamber or the underside of an overhang.
        hollowed += usize::from(cpu <= 0.0 && ys[at] < heights[at] - 1.0);
    }
    eprintln!(
        "{} cells: {sides} on the same side, {close} of {near} near the surface within 1 cm; {solid} solid, {hollowed} hollowed under the ground",
        places.len()
    );
    assert!(hollowed > places.len() / 100, "caves and overhangs to compare: {hollowed} hollowed cells");
    assert!(sides * 1000 >= places.len() * 998, "{sides} of {} cells on the same side of the ground", places.len());
    assert!(close * 1000 >= near * 990, "{close} of {near} near the surface within a centimetre");
}

#[test]
fn an_endless_volume_shows_its_generators_overhangs_and_caves() {
    let Some(mut renderer) = renderer() else { return };
    let world = Arc::new(caved_alpine());
    // Over steep ground, looking down the slope.
    let steep = (0..4000)
        .map(|i| [(i % 64) as f32 * 23.0 + 300.0, (i / 64) as f32 * 23.0 + 300.0])
        .find(|&[x, z]| (world.height_at(x + 2.0, z) - world.height_at(x - 2.0, z)).abs() > 5.0)
        .expect("steep ground in the mountains");
    let scene = generated_view(world.clone(), steep[0], steep[1], 8.0, 50.0);
    let caved = render(&mut renderer, &scene, 3);
    keep_image("generated caves.png", &caved);
    // The same without its Volume: the ground its height makes solid.
    let plain = Arc::new(without_rivers(&starter("Alpine")));
    let solid = render(&mut renderer, &generated_view(plain, steep[0], steep[1], 8.0, 50.0), 3);
    keep_image("generated without caves.png", &solid);
    let differ = (0..HEIGHT)
        .step_by(4)
        .flat_map(|y| (0..WIDTH).step_by(4).map(move |x| (x, y)))
        .filter(|&(x, y)| {
            let (a, b) = (rgb_at(&caved, x, y), rgb_at(&solid, x, y));
            (0..3).any(|i| (a[i] - b[i]).abs() > 30)
        })
        .count();
    assert!(differ * 20 > 14400, "the overhangs and caves change the view: {differ} of 14400 differ");
    // A cave's mouth: open air from half a metre to two under the ground, by the CPU's own Volume, looked into
    // from four metres over it.
    let volume = world.volume().unwrap();
    let open = |x: f32, z: f32| {
        let ground = world.height_at(x, z);
        let ys = [ground - 0.5, ground - 1.25, ground - 2.0];
        let carried = volume.carried(&[x; 3], &[z; 3], &[ground; 3]);
        let rows: Vec<&[f32]> = carried.rows().iter().map(Vec::as_slice).collect();
        let (mut density, mut under) = ([0.0; 3], [0.0; 3]);
        let cells = Cells { x: &[x; 3], y: &ys, z: &[z; 3], carried: &rows, size: 1.0 / 16.0 };
        volume.densities(cells, false, &mut density, &mut under);
        density.iter().all(|&d| d < 0.0)
    };
    let mouth = (0..20000)
        .map(|i| [(i % 141) as f32 * 7.3 - 500.0, (i / 141) as f32 * 7.1 - 500.0])
        .find(|&[x, z]| open(x, z))
        .expect("a cave open to the sky");
    let pixels = render(&mut renderer, &generated_view(world.clone(), mouth[0], mouth[1], 6.0, 90.0), 3);
    keep_image("generated cave mouth.png", &pixels);
    // And from inside a cave four metres under the ground, looking along it.
    let inside = |x: f32, z: f32| {
        let ground = world.height_at(x, z);
        let carried = volume.carried(&[x], &[z], &[ground]);
        let rows: Vec<&[f32]> = carried.rows().iter().map(Vec::as_slice).collect();
        let (mut density, mut under) = ([0.0], [0.0]);
        let cells = Cells { x: &[x], y: &[ground - 4.0], z: &[z], carried: &rows, size: 1.0 / 16.0 };
        volume.densities(cells, false, &mut density, &mut under);
        density[0] < -1.5
    };
    let cave = (0..40000)
        .map(|i| [(i % 199) as f32 * 3.1 - 300.0, (i / 199) as f32 * 3.3 - 300.0])
        .find(|&[x, z]| inside(x, z))
        .expect("a cave under the ground");
    let pixels = render(&mut renderer, &generated_view(world, cave[0], cave[1], -4.0, 5.0), 3);
    keep_image("generated inside a cave.png", &pixels);
}

/// What a house of [`house`] has.
#[derive(Clone, Copy, Default)]
struct House {
    roof: bool,
    door: bool,
    lantern: bool,
    window: bool,
    pillar: bool,
    /// The window's glass red and less clear.
    red_glass: bool,
    /// A pane of red glass in the east wall too, across from the window.
    far_window: bool,
}

/// A house 4 m square and 3 m tall printed on flat endless ground at
/// `(8, 2, 8)`: stone walls a quarter of a metre thick, with what `has`
/// says: a roof as thick; a door 1 m wide and 2 m tall in its east wall; a
/// lantern of glowing voxels in its north-west corner on the floor; a pane
/// of glass 1 m square in its west wall; a red pillar inside behind it; and
/// a pane of red glass across from the window in its east wall.
fn house(has: House) -> Arc<VoxelPrint> {
    let House { roof, door: doorway, lantern, window, pillar, red_glass, far_window } = has;
    let stone = [150, 146, 138, 255];
    let flame = [255, 186, 80, 255];
    let (glass, clear) = if red_glass { ([220, 40, 30], 8) } else { ([196, 222, 230], 14) };
    let mut settings = VoxelPrintSettings::default();
    settings.materials = vec![
        VoxelPrintMaterial { colour: [255, 186, 80], glass: 0, light: 14, sway: 0.0 },
        VoxelPrintMaterial { colour: glass, glass: clear, light: 0, sway: 0.0 },
        VoxelPrintMaterial { colour: [230, 30, 20], glass: 8, light: 0, sway: 0.0 },
    ];
    let glass = [glass[0], glass[1], glass[2], 255];
    let print = VoxelPrint::from_voxels(
        [64, 48, 64],
        16,
        Vec3::new(32.0, 0.0, 32.0),
        vec![stone, flame, glass, [200, 30, 30, 255], [230, 30, 20, 255]],
        settings,
        |c| {
            let [x, y, z] = c.map(|a| a as i32);
            let wall = x < 4 || x >= 60 || z < 4 || z >= 60;
            let top = y >= 44;
            let door = doorway && x >= 60 && (24..40).contains(&z) && y < 32;
            let pane = x < 4 && (24..40).contains(&z) && (16..32).contains(&y);
            let far_pane = x >= 60 && (24..40).contains(&z) && (16..32).contains(&y);
            let lamp = (6..10).contains(&x) && (6..10).contains(&z) && y < 6;
            let red = (16..32).contains(&x) && (20..44).contains(&z) && y < 40;
            if pillar && red {
                4
            } else if lantern && lamp {
                2
            } else if window && pane {
                3
            } else if far_window && far_pane {
                5
            } else if (wall && !door) || (roof && top) {
                1
            } else {
                0
            }
        },
    );
    Arc::new(print)
}

/// Flat endless ground 2 m up with `print` printed at `(8, 2, 8)`, seen
/// straight down from `height` metres over the ground there, the sun low in
/// the west, and the sky's light all round.
fn printed_from_above(print: Arc<VoxelPrint>, height: f32) -> World {
    let mut world = World::new();
    let ground = VoxelGround { height: 2.0, hills: 0.0, grass: 0.0, flowers: 0.0, ..VoxelGround::default() };
    let edits = VoxelEdits::from(vec![VoxelEdit::printed(print, Vec3::new(8.0, 2.0, 8.0), Quat::IDENTITY)]);
    let volume = VoxelVolume {
        size: Vec3::new(16.0, 8.0, 16.0),
        ground: Some(ground),
        endless: true,
        reach: 24.0,
        edits,
        ..VoxelVolume::default()
    };
    world.spawn((volume, Transform::default()));
    let down = Quat::from_rotation_x(std::f32::consts::FRAC_PI_2);
    world.spawn((
        Camera { near: 0.05, ..Camera::default() },
        Transform::new(Vec3::new(8.0, 2.0 + height, 8.0), down, Vec3::ONE),
    ));
    let towards_sun = Vec3::new(-35f32.to_radians().cos(), 35f32.to_radians().sin(), 0.0);
    let sun = Quat::from_rotation_arc(Vec3::Z, -towards_sun);
    world.spawn((Light::directional(Vec3::ONE, 3.0), Transform::new(Vec3::ZERO, sun, Vec3::ONE)));
    world.insert_resource(Sky { ambient: 0.6, ..Sky::default() });
    let anti_aliasing = AntiAliasing { mode: AntiAliasingMode::Off, ..AntiAliasing::default() };
    world.insert_resource(PostProcess { anti_aliasing, ..PostProcess::neutral() });
    world
}

/// The mean of the pixels within `r` of where `(x, z)` on the ground is,
/// seen from `height` metres over it.
fn mean_around(pixels: &[u8], height: f32, (x, z): (f32, f32), r: i32) -> [i32; 3] {
    let (px, py) = from_above(height, x, z);
    let mut sum = [0; 3];
    let mut n = 0;
    for dy in -r..=r {
        for dx in -r..=r {
            let c = rgb_at(pixels, (px as i32 + dx) as u32, (py as i32 + dy) as u32);
            (0..3).for_each(|i| sum[i] += c[i]);
            n += 1;
        }
    }
    sum.map(|v| v / n)
}

#[test]
fn a_room_under_a_roof_is_dark_but_for_its_door_and_its_lantern() {
    let Some(mut renderer) = renderer() else { return };
    // Seen from just under where the roof is, 2.6 m over the floor: the floor's middle and the corner by the lantern.
    let height = 2.6;
    let middle = (7.6, 8.4);
    let corner = (6.6, 6.6);
    // A white box of a model on the floor, its top half a metre up, by the south wall.
    let cube = renderer.primitive(Primitive::Cube).unwrap();
    let white = MaterialDesc { base_color: [0.8, 0.8, 0.8, 1.0], roughness: 0.9, ..MaterialDesc::default() };
    let white = renderer.add_material(&white).unwrap();
    let model = (8.8, 7.0);
    let mut shot = |has: House, name: &str| {
        let mut scene = printed_from_above(house(has), height);
        let placed = Transform::new(Vec3::new(model.0, 2.25, model.1), Quat::IDENTITY, Vec3::splat(0.5));
        scene.spawn((MeshRenderer::new(cube, white), placed));
        let pixels = render(&mut renderer, &scene, 12);
        keep_image(name, &pixels);
        pixels
    };
    let open = shot(House::default(), "room open to the sky.png");
    let sealed = shot(House { roof: true, ..House::default() }, "room sealed.png");
    let door = shot(House { roof: true, door: true, ..House::default() }, "room with a door.png");
    let lit = shot(House { roof: true, lantern: true, ..House::default() }, "room sealed with a lantern.png");
    let sum = |c: [i32; 3]| c.iter().sum::<i32>();
    let at = |pixels: &[u8], (x, z): (f32, f32)| sum(mean_around(pixels, height, (x, z), 4));
    let (open_middle, sealed_middle) = (at(&open, middle), at(&sealed, middle));
    // The model under the roof is as dark as the voxels round it.
    let (open_model, sealed_model) = (at(&open, model), at(&sealed, model));
    assert!(sealed_model * 4 < open_model, "the model sealed under the roof: {sealed_model} against {open_model}");
    assert!(
        sealed_middle * 4 < open_middle,
        "sealed under the roof: {sealed_middle} against {open_middle} open to the sky"
    );
    // A door lets some of the sky in: the floor by it lighter than by the far wall, which is lighter than sealed.
    let (by_door, far) = (at(&door, (9.4, 8.0)), at(&door, (6.6, 8.0)));
    assert!(
        by_door > far && far > sealed_middle,
        "by the door {by_door}, at the far wall {far}, sealed {sealed_middle}"
    );
    // The lantern lights the floor round it, warm, and the corner across the room less.
    let by_lantern = mean_around(&lit, height, corner, 4);
    let [r, _, b] = by_lantern;
    assert!(sum(by_lantern) > at(&sealed, corner) * 3, "by the lantern: {by_lantern:?}");
    assert!(r > b + 20, "the lantern's light is warm: {by_lantern:?}");
    let across = at(&lit, (9.4, 9.4));
    assert!(across < sum(by_lantern), "across the room {across}, by the lantern {}", sum(by_lantern));
}

#[test]
fn a_window_of_glass_voxels_shows_what_is_behind_it() {
    let Some(mut renderer) = renderer() else { return };
    // From 3 m west of the house, looking east at the middle of its west wall, with a red pillar inside behind it.
    let mut shot = |window: bool, name: &str| {
        let mut scene = printed_from_above(house(House { window, pillar: true, ..House::default() }), 2.6);
        let camera = scene.query::<(&Camera, &mut Transform)>().into_iter().next().unwrap().1;
        *camera =
            Transform::new(Vec3::new(3.0, 3.5, 8.0), Quat::from_rotation_y(std::f32::consts::FRAC_PI_2), Vec3::ONE);
        let pixels = render(&mut renderer, &scene, 12);
        keep_image(name, &pixels);
        pixels
    };
    let glass = shot(true, "window of glass.png");
    let wall = shot(false, "wall without a window.png");
    // The lower part of the window, where the sun through it falls on the pillar behind: the wall over the window
    // shades the pillar higher up.
    let middle = |pixels: &[u8]| {
        let mut sum = [0; 3];
        for dy in -6..=6 {
            for dx in -6..=6 {
                let c = rgb_at(pixels, (WIDTH as i32 / 2 + dx) as u32, (HEIGHT as i32 / 2 + 36 + dy) as u32);
                (0..3).for_each(|i| sum[i] += c[i]);
            }
        }
        sum.map(|v| v / 169)
    };
    // The red pillar through the glass, a little paler for it; the stone wall where there is none.
    let [r, g, b] = middle(&glass);
    assert!(r > g + 30 && r > b + 30, "the pillar through the window: {r} {g} {b}");
    let [r, g, b] = middle(&wall);
    assert!((r - g).abs() < 20 && (g - b).abs() < 20, "the wall: {r} {g} {b}");
    // Beside the window, the wall alike in both.
    let beside = |pixels: &[u8]| rgb_at(pixels, WIDTH / 2, HEIGHT / 2 + 100);
    let (a, b) = (beside(&glass), beside(&wall));
    assert!((0..3).all(|i| (a[i] - b[i]).abs() < 12), "the wall beside the window: {a:?} and {b:?}");
}

#[test]
fn a_lamp_inside_a_house_of_voxels_lights_no_ground_outside_its_walls() {
    let Some(mut renderer) = renderer() else { return };
    // At night, seen from 10 m over the ground: the ground a metre outside the west wall, and a model's top there.
    let height = 10.0;
    let outside = (5.0, 8.0);
    let cube = renderer.primitive(Primitive::Cube).unwrap();
    let white = MaterialDesc { base_color: [0.8, 0.8, 0.8, 1.0], roughness: 0.9, ..MaterialDesc::default() };
    let white = renderer.add_material(&white).unwrap();
    let model = (5.0, 9.6);
    let mut shot = |lamp: Option<Vec3>, name: &str| {
        let mut scene = printed_from_above(house(House { roof: true, ..House::default() }), height);
        for light in scene.query::<&mut Light>() {
            light.intensity = 0.0;
        }
        scene.insert_resource(Sky { ambient: 0.02, ..Sky::default() });
        if let Some(at) = lamp {
            scene.spawn((Light::point(Vec3::new(1.0, 0.85, 0.6), 60.0, 9.0), Transform::from_position(at)));
        }
        let placed = Transform::new(Vec3::new(model.0, 2.25, model.1), Quat::IDENTITY, Vec3::splat(0.5));
        scene.spawn((MeshRenderer::new(cube, white), placed));
        let pixels = render(&mut renderer, &scene, 6);
        keep_image(name, &pixels);
        pixels
    };
    let dark = shot(None, "lamp none.png");
    let inside = shot(Some(Vec3::new(8.0, 3.5, 8.0)), "lamp inside the house.png");
    let out = shot(Some(Vec3::new(3.5, 3.5, 8.0)), "lamp outside the house.png");
    let sum = |c: [i32; 3]| c.iter().sum::<i32>();
    let at = |pixels: &[u8], (x, z): (f32, f32)| sum(mean_around(pixels, height, (x, z), 3));
    let (none, from_inside, from_outside) = (at(&dark, outside), at(&inside, outside), at(&out, outside));
    // The lamp outside lights the ground there; the one inside, behind the wall, doesn't.
    assert!(from_outside > none + 60, "lit by the lamp beside it: {from_outside} against {none}");
    assert!(from_inside < none + 12, "not lit through the wall: {from_inside} against {none}");
    // Nor the model standing outside.
    let (none, from_inside) = (at(&dark, model), at(&inside, model));
    assert!(from_inside < none + 12, "the model outside not lit through the wall: {from_inside} against {none}");
}

#[test]
fn the_sun_through_red_glass_falls_red() {
    let Some(mut renderer) = renderer() else { return };
    // Roofless, the low sun from the west through the window onto the floor, seen from 8 m over it: where the floor
    // is brightest, the patch of sun.
    let height = 8.0;
    let mut shot = |red_glass: bool, name: &str| {
        let has = House { window: true, red_glass, ..House::default() };
        let pixels = render(&mut renderer, &printed_from_above(house(has), height), 6);
        keep_image(name, &pixels);
        let mut brightest = [0; 3];
        for k in 0..400 {
            let (x, z) = (6.4 + (k % 20) as f32 * 0.16, 7.4 + (k / 20) as f32 * 0.06);
            let c = mean_around(&pixels, height, (x, z), 1);
            if c.iter().sum::<i32>() > brightest.iter().sum::<i32>() {
                brightest = c;
            }
        }
        brightest
    };
    let clear = shot(false, "sun through clear glass.png");
    let red = shot(true, "sun through red glass.png");
    // The grass floor is green where the sun comes through clear glass; through red, far less green, as red as it.
    assert!(clear[1] > clear[0], "through clear glass: {clear:?}");
    assert!(red[1] * 10 < clear[1] * 7, "through red glass, less green: {red:?} against {clear:?}");
    assert!(red[0] * clear[1] > clear[0] * red[1] * 3 / 2, "through red glass, redder: {red:?} against {clear:?}");
}

#[test]
fn a_lamp_through_red_glass_lights_the_ground_outside_red() {
    let Some(mut renderer) = renderer() else { return };
    // At night, a roofed house with a white lamp inside, high by its west window: the ground 2 m outside the window,
    // where the lamp's light comes down through it, seen from 10 m over the ground.
    let height = 10.0;
    let outside = (4.0, 8.0);
    let mut shot = |window: bool, red_glass: bool, name: &str| {
        let has = House { roof: true, window, red_glass, ..House::default() };
        let mut scene = printed_from_above(house(has), height);
        for light in scene.query::<&mut Light>() {
            light.intensity = 0.0;
        }
        scene.insert_resource(Sky { ambient: 0.02, ..Sky::default() });
        scene.spawn((Light::point(Vec3::ONE, 80.0, 9.0), Transform::from_position(Vec3::new(7.0, 4.4, 8.0))));
        let pixels = render(&mut renderer, &scene, 6);
        keep_image(name, &pixels);
        mean_around(&pixels, height, outside, 3)
    };
    let wall = shot(false, false, "lamp behind a wall.png");
    let clear = shot(true, false, "lamp through clear glass.png");
    let red = shot(true, true, "lamp through red glass.png");
    let sum = |c: [i32; 3]| c.iter().sum::<i32>();
    // Through clear glass the lamp lights the grass outside, green; through red, as much red and far less green.
    assert!(sum(clear) > sum(wall) + 40, "lit through clear glass: {clear:?} against {wall:?}");
    assert!(red[1] * 10 < clear[1] * 6, "through red glass, less green: {red:?} against {clear:?}");
    assert!(red[0] * clear[1] > clear[0] * red[1] * 3 / 2, "through red glass, redder: {red:?} against {clear:?}");
}

#[test]
fn glass_behind_glass_is_drawn_and_not_over_what_stands_between() {
    let Some(mut renderer) = renderer() else { return };
    // From 4 m west of the house, looking east through its clear west window and the red one across the room from
    // it, with a white cube standing in the room between them: through both panes, the sky beyond is red; the cube
    // is seen through the clear pane alone, as without the red one.
    let cube = renderer.primitive(Primitive::Cube).unwrap();
    let white = MaterialDesc { base_color: [0.8, 0.8, 0.8, 1.0], roughness: 0.9, ..MaterialDesc::default() };
    let white = renderer.add_material(&white).unwrap();
    let eye = Vec3::new(4.0, 3.5, 8.0);
    let east = Quat::from_rotation_y(std::f32::consts::FRAC_PI_2);
    let mut shot = |far_window: bool, name: &str| {
        let mut scene = printed_from_above(house(House { window: true, far_window, ..House::default() }), 8.0);
        for (_, place) in scene.query::<(&Camera, &mut Transform)>() {
            *place = Transform::new(eye, east, Vec3::ONE);
        }
        let placed = Transform::new(Vec3::new(8.0, 3.5, 8.0), Quat::IDENTITY, Vec3::splat(0.3));
        scene.spawn((MeshRenderer::new(cube, white), placed));
        let pixels = render(&mut renderer, &scene, 6);
        keep_image(name, &pixels);
        pixels
    };
    let one = shot(false, "glass one pane.png");
    let two = shot(true, "glass two panes.png");
    // Where on the picture a point is.
    let aspect = WIDTH as f32 / HEIGHT as f32;
    let tan = (Camera::default().fov_y_for(aspect) * 0.5).tan();
    let (forward, up) = (east * Vec3::Z, east * Vec3::Y);
    let right = up.cross(forward);
    let at = |pixels: &[u8], point: Vec3| {
        let v = point - eye;
        let (x, y) = (v.dot(right) / v.dot(forward) / (tan * aspect), v.dot(up) / v.dot(forward) / tan);
        let (px, py) = (((x + 1.0) * 0.5 * WIDTH as f32) as u32, ((1.0 - y) * 0.5 * HEIGHT as f32) as u32);
        let mut sum = [0; 3];
        for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
            let c = rgb_at(pixels, px + dx, py + dy);
            for (total, c) in sum.iter_mut().zip(c) {
                *total += c / 4;
            }
        }
        sum
    };
    // Beside the cube, through both windows, the sky beyond the far pane, red through it; and the cube's middle.
    let red = at(&two, Vec3::new(10.0, 3.6, 8.35));
    assert!(red[0] > red[1] + 12 && red[0] > red[2] + 6, "the sky through both panes, red: {red:?}");
    let middle = Vec3::new(7.85, 3.5, 8.0);
    let (alone, between) = (at(&one, middle), at(&two, middle));
    for i in 0..3 {
        assert!(
            (alone[i] - between[i]).abs() <= 6,
            "the cube untouched by the pane behind it: {between:?} against {alone:?}"
        );
    }
}

#[test]
fn voxels_shadow_the_sea_beside_them() {
    let Some(mut renderer) = renderer() else { return };
    // The field's pillar moved to the volume's east edge, in calm sea half a metre deep: its shadow on the open
    // water east of the volume, which the sea's surface takes as it takes the shadow maps'.
    let mut world = field(false);
    for volume in world.query::<&mut VoxelVolume>() {
        volume.stamps[0].at = Vec3::new(15.0, 1.0, 8.0);
    }
    let calm = Ocean { weather: Weather::Custom, wind: 0.2, swell_wind: 0.2, ..Ocean::default() };
    world.spawn((calm, Transform::from_position(Vec3::new(0.0, 1.5, 0.0))));
    let pixels = render(&mut renderer, &world, 6);
    keep_image("voxel shadow on the sea.png", &pixels);
    let brightness = |x: f32, z: f32| mean_around(&pixels, 19.5, (x, z), 4).iter().sum::<i32>();
    let (open, shadowed) = (brightness(17.5, 5.0), brightness(17.5, 8.0));
    assert!(shadowed * 4 < open * 3, "the pillar's shadow on the sea: {shadowed} against {open}");
}

/// The house `has`, roofed, lit by the GI's probes in place of the light kept round the camera, the sun low and bright
/// from `towards_sun`, seen looking up from its floor at its ceiling: the mean colour of 25 pixels of the ceiling
/// round the middle of the picture, which takes only what bounces.
fn gi_ceiling(renderer: &mut Renderer, has: House, towards_sun: Vec3, name: &str) -> [i32; 3] {
    let cube = renderer.primitive(Primitive::Cube).unwrap();
    let grey = renderer.add_material(&MaterialDesc::default()).unwrap();
    let mut scene = printed_from_above(house(has), 2.6);
    scene.spawn((MeshRenderer::new(cube, grey), Transform::from_position(Vec3::new(-6.0, 2.5, -6.0))));
    let up = Quat::from_rotation_x(-std::f32::consts::FRAC_PI_2);
    for (_, place) in scene.query::<(&Camera, &mut Transform)>() {
        *place = Transform::new(Vec3::new(7.4, 2.4, 8.0), up, Vec3::ONE);
    }
    // A bright sun, so what bounces off its patch on the floor shows at this exposure.
    for (light, place) in scene.query::<(&mut Light, &mut Transform)>() {
        place.rotation = Quat::from_rotation_arc(Vec3::Z, -towards_sun);
        light.intensity = 30.0;
    }
    let mut post = PostProcess::neutral();
    post.anti_aliasing = AntiAliasing { mode: AntiAliasingMode::Off, ..AntiAliasing::default() };
    post.global_illumination =
        voxear_render::GlobalIllumination { enabled: true, probe_spacing: 0.5, ..Default::default() };
    scene.insert_resource(post);
    let pixels = render(renderer, &scene, 200);
    keep_image(name, &pixels);
    let mut sum = [0; 3];
    for k in 0..25 {
        let (x, y) = (WIDTH / 2 - 100 + (k % 5) * 50, HEIGHT / 2 - 60 + (k / 5) * 30);
        let c = rgb_at(&pixels, x, y);
        for (total, c) in sum.iter_mut().zip(c) {
            *total += c;
        }
    }
    sum.map(|c| c / 25)
}

#[test]
fn with_the_gi_on_its_probes_see_the_voxels_a_shut_room_dark_and_sun_in_at_its_door_bouncing_round_it() {
    let Some(mut renderer) = renderer() else { return };
    // The sun low in the east, so it shines in at the door onto the floor.
    let towards_sun = Vec3::new(35f32.to_radians().cos(), 35f32.to_radians().sin(), 0.0);
    let sealed = House { roof: true, ..House::default() };
    let sealed = gi_ceiling(&mut renderer, sealed, towards_sun, "gi ceiling sealed.png").iter().sum::<i32>();
    let door = House { roof: true, door: true, ..House::default() };
    let door = gi_ceiling(&mut renderer, door, towards_sun, "gi ceiling with a door.png").iter().sum::<i32>();
    assert!(sealed < 6, "shut under the roof, the ceiling dark: {sealed}");
    assert!(door > sealed + 10, "the sun in at the door bouncing up to the ceiling: {door} against {sealed} shut");
}

#[test]
fn with_the_gi_on_the_sun_through_red_glass_bounces_red() {
    let Some(mut renderer) = renderer() else { return };
    // The sun low in the west, in at the window onto the floor, and the ceiling over it lit by what bounces.
    let towards_sun = Vec3::new(-35f32.to_radians().cos(), 35f32.to_radians().sin(), 0.0);
    let mut shot = |red_glass: bool, name: &str| {
        let has = House { roof: true, window: true, red_glass, ..House::default() };
        gi_ceiling(&mut renderer, has, towards_sun, name)
    };
    let clear = shot(false, "gi ceiling clear window.png");
    let red = shot(true, "gi ceiling red window.png");
    // Through clear glass the ceiling takes the green of the grass floor; through red, as red as it is green or more.
    assert!(clear[1] > clear[0] && clear[1] > 4, "through clear glass, green: {clear:?}");
    assert!(red[0] * clear[1] > clear[0] * red[1] * 2, "through red glass, redder: {red:?} against {clear:?}");
}

/// A room 15 m square and 5 m tall sealed in stone a metre thick, as the
/// blocks test's sealed room is, seen from a corner towards where its lamp,
/// a metre cube of voxels glowing as a block of light 15 in the colour a
/// world of blocks' light has, stands on the floor; the room's inside from
/// 24 to 39 m along X and Z.
fn sealed_voxel_room(renderer: &mut Renderer, lamp: bool) -> Vec<u8> {
    let stone = [128, 128, 132, 255];
    let glow = [255, 183, 108, 255];
    let mut settings = VoxelPrintSettings::default();
    settings.materials = vec![VoxelPrintMaterial { colour: [255, 183, 108], glass: 0, light: 15, sway: 0.0 }];
    let print = VoxelPrint::from_voxels([272, 112, 272], 16, Vec3::ZERO, vec![stone, glow], settings, |c| {
        let [x, y, z] = c.map(|a| a as i32);
        let inside = (16..256).contains(&x) && (16..96).contains(&y) && (16..256).contains(&z);
        let lit = lamp && (176..192).contains(&x) && (16..32).contains(&y) && (176..192).contains(&z);
        if lit {
            2
        } else if inside {
            0
        } else {
            1
        }
    });
    let mut world = World::new();
    let ground = VoxelGround { height: 2.0, hills: 0.0, grass: 0.0, flowers: 0.0, ..VoxelGround::default() };
    let edits = VoxelEdits::from(vec![VoxelEdit::printed(Arc::new(print), Vec3::new(23.0, 2.0, 23.0), Quat::IDENTITY)]);
    let volume = VoxelVolume {
        size: Vec3::new(16.0, 12.0, 16.0),
        ground: Some(ground),
        endless: true,
        reach: 32.0,
        edits,
        ..VoxelVolume::default()
    };
    world.spawn((volume, Transform::default()));
    let view = Quat::from_rotation_y(45f32.to_radians()) * Quat::from_rotation_x(0.25);
    world.spawn((Camera::default(), Transform::new(Vec3::new(25.5, 6.0, 25.5), view, Vec3::ONE)));
    let sun = Quat::from_rotation_arc(Vec3::Z, Vec3::new(0.3, -0.8, 0.5).normalize());
    world.spawn((Light::directional(Vec3::ONE, 4.0), Transform::new(Vec3::ZERO, sun, Vec3::ONE)));
    world.insert_resource(Sky { ambient: 1.0, ..Sky::default() });
    let mut post = PostProcess::neutral();
    post.anti_aliasing = AntiAliasing { mode: AntiAliasingMode::Off, sharpness: 0.0, ..AntiAliasing::default() };
    world.insert_resource(post);
    render(renderer, &world, 12)
}

#[test]
fn a_sealed_room_of_voxels_is_dark_but_round_its_lamp_as_a_room_of_blocks_is() {
    let Some(mut renderer) = renderer() else { return };
    let dark = sealed_voxel_room(&mut renderer, false);
    let lamp = sealed_voxel_room(&mut renderer, true);
    keep_image("voxels sealed room.png", &dark);
    keep_image("voxels sealed room lamp.png", &lamp);
    let mean = |pixels: &[u8]| {
        pixels.chunks(4).map(|p| f32::from(p[0]) + f32::from(p[1]) + f32::from(p[2])).sum::<f32>()
            / (pixels.len() / 4 * 3) as f32
    };
    // As the blocks test asks of its room: no light gets in, the lamp lights it, warm.
    let (unlit, lit) = (mean(&dark), mean(&lamp));
    assert!(unlit < 3.0, "no light gets into it: {unlit:.2}");
    assert!(lit > unlit + 15.0, "the lamp lights it: {lit:.1} against {unlit:.2}");
    let warm = lamp.chunks(4).filter(|p| u32::from(p[0]) + u32::from(p[1]) + u32::from(p[2]) > 60);
    let (red, blue) = warm.fold((0u64, 0u64), |(r, b), p| (r + u64::from(p[0]), b + u64::from(p[2])));
    assert!(red > blue * 3 / 2, "the lamp's light is warm: red {red} against blue {blue}");
}

#[test]
fn foliage_seen_against_the_sun_glows_with_the_light_through_it() {
    let Some(mut renderer) = renderer() else { return };
    // A wood on Rolling Hills from 25 m up, looking down across it, towards the low sun in the west and away from it. Against the sun the foliage shows the sides the sun doesn't reach, lit by what scatters through the leaves
    // and blades: brighter than the sky's light alone leaves them, measured against the foliage lit from behind.
    let hills = Arc::new(without_rivers(&starter("Rolling Hills")));
    let mut shot = |yaw: f32, name: &str| {
        let mut scene = with_trees(generated_view(hills.clone(), 8.0, 8.0, 25.0, 20.0));
        let look = Quat::from_rotation_y(yaw) * Quat::from_rotation_x(20f32.to_radians());
        for (_, place) in scene.query::<(&Camera, &mut Transform)>() {
            place.rotation = look;
        }
        let pixels = render(&mut renderer, &scene, 6);
        keep_image(name, &pixels);
        // The mean brightness of the green pixels, the foliage's.
        let (mut sum, mut count) = (0i64, 0i64);
        for y in (0..HEIGHT).step_by(2) {
            for x in (0..WIDTH).step_by(2) {
                let [r, g, b] = rgb_at(&pixels, x, y);
                if g > r + 8 && g > b + 8 {
                    sum += i64::from(r + g + b);
                    count += 1;
                }
            }
        }
        assert!(count > 2000, "{name}: foliage in view: {count}");
        sum as f32 / count as f32
    };
    let against = shot(-std::f32::consts::FRAC_PI_2, "foliage against the sun.png");
    let behind = shot(std::f32::consts::FRAC_PI_2, "foliage with the sun behind.png");
    eprintln!("foliage against the sun {against:.1}, with it behind {behind:.1}");
    // Without the light through it, 0.57; matte, so with no sheen of the sky against the sun either, 0.65.
    assert!(against > behind * 0.62, "against the sun {against:.1}, with it behind {behind:.1}");
}

/// A cube and a ball of milky crystal, each 1.5 m across, printed on flat ground, the low sun from the west, seen
/// from the south a little above them: the picture, and where on it a point is.
fn crystals(renderer: &mut Renderer, name: &str) -> (Vec<u8>, impl Fn(Vec3) -> (u32, u32)) {
    let crystal = [236, 240, 246];
    let mut settings = VoxelPrintSettings::default();
    settings.materials = vec![VoxelPrintMaterial { colour: crystal, glass: 7, light: 0, sway: 0.0 }];
    let print = VoxelPrint::from_voxels(
        [64, 24, 24],
        16,
        Vec3::new(32.0, 0.0, 12.0),
        vec![[crystal[0], crystal[1], crystal[2], 255]],
        settings,
        |c| {
            let [x, y, z] = c.map(|a| a as i32);
            let cube = x < 24;
            let ball = {
                let o = [x as f32 - 51.5, y as f32 - 11.5, z as f32 - 11.5];
                o[0] * o[0] + o[1] * o[1] + o[2] * o[2] < 144.0
            };
            u8::from(cube || ball)
        },
    );
    let mut scene = printed_from_above(Arc::new(print), 8.0);
    let eye = Vec3::new(8.0, 3.6, 3.5);
    let look = Quat::from_rotation_x(14f32.to_radians());
    for (_, place) in scene.query::<(&Camera, &mut Transform)>() {
        *place = Transform::new(eye, look, Vec3::ONE);
    }
    scene.insert_resource(PostProcess::neutral());
    let pixels = render(renderer, &scene, 40);
    keep_image(name, &pixels);
    let aspect = WIDTH as f32 / HEIGHT as f32;
    let tan = (Camera::default().fov_y_for(aspect) * 0.5).tan();
    let (forward, up) = (look * Vec3::Z, look * Vec3::Y);
    let right = up.cross(forward);
    let at = move |point: Vec3| {
        let v = point - eye;
        let (x, y) = (v.dot(right) / v.dot(forward) / (tan * aspect), v.dot(up) / v.dot(forward) / tan);
        (((x + 1.0) * 0.5 * WIDTH as f32) as u32, ((1.0 - y) * 0.5 * HEIGHT as f32) as u32)
    };
    (pixels, at)
}

#[test]
fn a_block_of_crystal_glows_on_its_sunlit_side_and_dims_away_from_it() {
    let Some(mut renderer) = renderer() else { return };
    let (pixels, at) = crystals(&mut renderer, "crystals.png");
    // The cube's south face, which the camera sees, the sun coming from the west: brighter near its west edge, where
    // the sun comes into it through the least crystal, than near its east edge; and lit all over by what scatters in
    // it, not dark as a face out of the sun.
    let mean = |point: Vec3| {
        let (x, y) = at(point);
        let mut sum = 0;
        for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1), (2, 0), (0, 2), (2, 2), (1, 2), (2, 1)] {
            sum += rgb_at(&pixels, x + dx, y + dy).iter().sum::<i32>();
        }
        sum / 9
    };
    let (west, east) = (mean(Vec3::new(6.15, 2.75, 7.25)), mean(Vec3::new(7.35, 2.75, 7.25)));
    eprintln!("the cube's face: west {west}, east {east}");
    assert!(west > east + 15, "brighter towards the sun: west {west}, east {east}");
    assert!(east > 90, "lit through: east {east}");
}

#[test]
fn a_flat_wall_of_voxels_has_no_lone_dark_pixels() {
    let Some(mut renderer) = renderer() else { return };
    // The sealed room lit by its lamp: its walls, floor and ceiling flat stone. A pixel far darker than all four
    // beside it, where they are lit, is one neither voxel pass drew.
    let pixels = sealed_voxel_room(&mut renderer, true);
    keep_image("voxels lone dark pixels.png", &pixels);
    let sum = |x: u32, y: u32| rgb_at(&pixels, x, y).iter().sum::<i32>();
    let mut lone = Vec::new();
    for y in 1..HEIGHT - 1 {
        for x in 1..WIDTH - 1 {
            let here = sum(x, y);
            let beside = [sum(x - 1, y), sum(x + 1, y), sum(x, y - 1), sum(x, y + 1)];
            let least = *beside.iter().min().unwrap();
            if least > 45 && here * 2 < least {
                lone.push((x, y));
            }
        }
    }
    assert!(lone.len() <= 2, "{} lone dark pixels, the first {:?}", lone.len(), &lone[..lone.len().min(8)]);
}

/// The frame's cost at 1920×1080 of a street of houses printed into Rolling
/// Hills without its rivers, seen from 20 m up, with models
/// standing among them: each pass and the whole frame the least of 60
/// frames, with the post-processing off and with its usual ambient
/// occlusion and contact shadows. Their windows' colours are a fifth solid,
/// so they are glass where voxels can be see-through. Run by hand:
/// `cargo test -p voxear_render --test voxels measure_a_street_of_houses -- --ignored --nocapture`,
/// with `VOXEAR_TEST_OUTPUT` naming a folder for the pictures.
#[test]
#[ignore]
fn measure_a_street_of_houses() {
    let Ok(mut renderer) = Renderer::new_offscreen(1920, 1080, &RendererSettings::default()) else { return };
    let hills = Arc::new(without_rivers(&starter("Rolling Hills")));
    let stone = [150, 146, 138, 255];
    let glass = [196, 222, 230, 50];
    let roof = [120, 60, 44, 255];
    let print = VoxelPrint::from_voxels(
        [80, 64, 96],
        16,
        Vec3::new(40.0, 0.0, 48.0),
        vec![stone, glass, roof],
        VoxelPrintSettings::default(),
        |c| {
            let [x, y, z] = c.map(|a| a as i32);
            // A roof rising to a ridge along Z, a quarter of a metre thick, over walls with gables at its ends.
            let ridge = 44 + (40 - (x - 40).abs()) / 2;
            let roofing = y >= 44 && y <= ridge && y + 4 > ridge;
            let wall = ((x < 4 || x >= 76) && y < 44) || ((z < 4 || z >= 92) && y <= ridge);
            let window = (x < 4 || x >= 76) && (z % 32) >= 10 && (z % 32) < 22 && (16..34).contains(&y);
            let door = z < 4 && (32..48).contains(&x) && y < 34;
            if roofing {
                3
            } else if window {
                2
            } else if wall && !door {
                1
            } else {
                0
            }
        },
    );
    let print = Arc::new(print);
    let cases = [
        ("post off", PostProcess::neutral(), false),
        ("post on", PostProcess::default(), false),
        ("at night with lamps", PostProcess::default(), true),
        (
            "with the GI",
            PostProcess {
                global_illumination: GlobalIllumination { enabled: true, ..Default::default() },
                ..PostProcess::default()
            },
            false,
        ),
    ];
    for (name, post, night) in cases {
        let mut scene = generated_view(hills.clone(), 8.0, 8.0, 20.0, 35.0);
        let volume = scene.query::<&VoxelVolume>().into_iter().next().unwrap().clone();
        let mut edits = Vec::new();
        for (i, &(x, z)) in
            [(1.0, 22.0), (15.0, 20.0), (2.0, 34.0), (16.0, 32.0), (0.0, 46.0), (14.0, 44.0)].iter().enumerate()
        {
            let Some(ground) = voxear_render::voxel_raycast(&volume, Vec3::ZERO, Vec3::new(x, 47.0, z), -Vec3::Y, 47.0)
            else {
                continue;
            };
            let turn = Quat::from_rotation_y(if i % 2 == 0 { 0.0 } else { std::f32::consts::PI });
            edits.push(VoxelEdit::printed(print.clone(), ground.point - Vec3::Y * 0.5, turn));
        }
        for volume in scene.query::<&mut VoxelVolume>() {
            volume.reach = 64.0;
            volume.edits = VoxelEdits::from(edits.clone());
        }
        let anti_aliasing = AntiAliasing { mode: AntiAliasingMode::Off, ..AntiAliasing::default() };
        scene.insert_resource(PostProcess { anti_aliasing, ..post });
        // At night, the sun out and a lamp by each of the twelve figures.
        if night {
            for light in scene.query::<&mut Light>() {
                light.intensity = 0.0;
            }
        }
        // Models standing in the street: boxes a person's size.
        let cube = renderer.primitive(Primitive::Cube).unwrap();
        let cloth = MaterialDesc { base_color: [0.5, 0.35, 0.25, 1.0], roughness: 0.8, ..MaterialDesc::default() };
        let cloth = renderer.add_material(&cloth).unwrap();
        for k in 0..12 {
            let (x, z) = (6.5 + (k % 3) as f32 * 1.5, 22.0 + (k / 3) as f32 * 6.0);
            if let Some(ground) =
                voxear_render::voxel_raycast(&volume, Vec3::ZERO, Vec3::new(x, 47.0, z), -Vec3::Y, 47.0)
            {
                let placed = Transform::new(ground.point + Vec3::Y * 0.9, Quat::IDENTITY, Vec3::new(0.5, 1.8, 0.3));
                scene.spawn((MeshRenderer::new(cube, cloth), placed));
                if night {
                    let lamp = Light::point(Vec3::new(1.0, 0.8, 0.55), 40.0, 8.0);
                    scene.spawn((lamp, Transform::from_position(ground.point + Vec3::new(0.8, 2.5, 0.0))));
                }
            }
        }
        renderer.render(&scene, 0.0).unwrap();
        assert!(renderer.make_voxel_volumes(&scene, std::time::Duration::from_secs(60)).unwrap());
        let mut least: std::collections::BTreeMap<String, f32> = Default::default();
        let mut frame = f32::MAX;
        for i in 0..90 {
            renderer.render(&scene, i as f32 / 60.0).unwrap();
            if i >= 30 {
                for (pass, ms) in renderer.timings() {
                    let kept = least.entry(pass.clone()).or_insert(f32::MAX);
                    *kept = kept.min(*ms);
                }
                frame = frame.min(renderer.gpu_frame_ms());
            }
        }
        let voxels: Vec<_> = least.iter().filter(|(pass, _)| pass.contains("oxel") || pass.contains("DDGI")).collect();
        let depth: f32 = least.iter().filter(|(pass, _)| pass.starts_with("Depth")).map(|(_, ms)| ms).sum();
        eprintln!("{name}: frame {frame:.2} ms, depth passes {depth:.2} ms, {voxels:?}");
        if let Ok(dir) = std::env::var("VOXEAR_TEST_OUTPUT") {
            let (w, h, pixels) = renderer.read_pixels().unwrap();
            let file = std::fs::File::create(std::path::Path::new(&dir).join(format!("street, {name}.png"))).unwrap();
            let mut encoder = png::Encoder::new(file, w, h);
            encoder.set_color(png::ColorType::Rgba);
            encoder.write_header().unwrap().write_image_data(&pixels).unwrap();
        }
    }
}

/// Rolling Hills with oaks and pines seen from over a hillside across the
/// land, looking down at `pitch` degrees: full detail as far as `reach`,
/// then coarser rings as far as `distance`.
fn far_view(reach: f32, distance: f32, pitch: f32) -> World {
    let hills = Arc::new(without_rivers(&starter("Rolling Hills")));
    let mut scene = with_trees(generated_view(hills, 8.0, 8.0, 40.0, pitch));
    for volume in scene.query::<&mut VoxelVolume>() {
        volume.trees.iter_mut().for_each(|kind| kind.per_hectare *= 0.3);
        volume.reach = reach;
        volume.distance = distance;
        volume.size.y = 64.0;
    }
    scene
}

/// What `renderer` holds on the GPU over the box of voxels from `low`,
/// `size` a side, for `scene`'s endless volume, against what the CPU finds
/// (`VoxelSolids`): every voxel the GPU keeps is solid on the CPU with open
/// air beside it, and every such voxel the GPU keeps, where `edited` says a
/// voxel or one beside it is edited (given each voxel and its column's
/// ground). Gives how many differ there, how many the GPU keeps, and what
/// it keeps at each, X fastest. Elsewhere the GPU keeps a row of voxels
/// under the ground's sides that no one sees, and a generator's height may
/// round to the voxel over or under on the CPU at a few columns, which are
/// counted apart.
fn gpu_against_cpu(
    renderer: &Renderer,
    scene: &World,
    (low, size): ([i32; 3], [i32; 3]),
    edited: &dyn Fn(voxear_core::math::IVec3, i32) -> bool,
) -> (usize, usize, Vec<u32>) {
    let (entity, volume) = scene
        .query_ref::<(voxear_ecs::Entity, &VoxelVolume)>()
        .into_iter()
        .map(|(entity, volume)| (entity, volume.clone()))
        .next()
        .unwrap();
    let mut cells = Vec::new();
    for z in 0..size[2] {
        for y in 0..size[1] {
            for x in 0..size[0] {
                cells.push([low[0] + x, low[1] + y, low[2] + z]);
            }
        }
    }
    let (found, _) = renderer.voxels_on_gpu(entity, &cells).unwrap().expect("an endless volume");
    // The CPU's, with a border of one for the air beside each.
    let solids = voxear_render::VoxelSolids::of(&volume).unwrap();
    let wide = size.map(|a| a + 2);
    let mut solid = vec![false; (wide[0] * wide[1] * wide[2]) as usize];
    solids.fill(low.map(|a| a - 1), wide, &mut solid);
    let at = |x: i32, y: i32, z: i32| solid[((x + 1) + wide[0] * ((y + 1) + wide[1] * (z + 1))) as usize];
    let heights = solids.heights([low[0] - 1, low[2] - 1], [wide[0], wide[2]]);
    let height = |x: i32, z: i32| heights[((x + 1) + wide[0] * (z + 1)) as usize];
    let near = |x: i32, y: i32, z: i32| {
        [(0, 0, 0), (1, 0, 0), (-1, 0, 0), (0, 1, 0), (0, -1, 0), (0, 0, 1), (0, 0, -1)].iter().any(|&(dx, dy, dz)| {
            let c = voxear_core::math::IVec3::new(low[0] + x + dx, low[1] + y + dy, low[2] + z + dz);
            edited(c, height(x + dx, z + dz))
        })
    };
    let (mut differ, mut kept, mut apart) = (0, 0, 0);
    let mut shown = 0;
    for z in 0..size[2] {
        for y in 0..size[1] {
            for x in 0..size[0] {
                let seen = at(x, y, z)
                    && [(1, 0, 0), (-1, 0, 0), (0, 1, 0), (0, -1, 0), (0, 0, 1), (0, 0, -1)]
                        .iter()
                        .any(|&(dx, dy, dz)| !at(x + dx, y + dy, z + dz));
                let gpu = found[(x + size[0] * (y + size[1] * z)) as usize] != 0;
                kept += usize::from(gpu);
                if gpu != seen && !near(x, y, z) {
                    apart += 1;
                } else if gpu != seen {
                    differ += 1;
                    if shown < 8 {
                        eprintln!("at {:?}: the GPU {}, the CPU {}", [low[0] + x, low[1] + y, low[2] + z], gpu, seen);
                        shown += 1;
                    }
                }
            }
        }
    }
    if apart > 0 {
        eprintln!("{apart} voxels of the ground no edit reaches differ");
    }
    (differ, kept, found)
}

#[test]
fn an_endless_volume_hundreds_of_metres_tall_keeps_its_highest_ground_as_the_cpu_does() {
    use voxear_terrain::generate::{
        nodes::{PaintedMapKind, PaintedMapNode},
        painted::{Painted, PaintedMaps},
    };
    let Some(mut renderer) = renderer() else { return };
    // A hill painted 360 m high round (60, 0), steep on its sides, in a volume 400 m tall whose floor is under the
    // low ground: its top is a hundred sectors up, its columns' bands far apart.
    let painted = Painted::new(9, PaintedMaps::default());
    painted.change(|maps| maps.height.paint([60.0, 0.0], 70.0, 0.6, &|_, cover| Some(cover * 360.0)));
    let height =
        NodeKind::PaintedMap(PaintedMapNode { map: PaintedMapKind::Height, default: 0.0, painted: Some(painted) });
    let world = Arc::new(node_world(height, 0, &[]));
    let summit = world.height_at(60.0, 0.0);
    assert!(summit > 300.0, "the summit stands {summit:.1} m high");
    let mut scene = generated_view(world.clone(), -10.0, 0.0, 20.0, -25.0);
    // The summit is flat: its top half a voxel from a voxel's edge, where the GPU's rounding and the CPU's agree.
    let low_ground = world.height_at(-10.0, 0.0) - 8.0;
    let floor = summit - (((summit - low_ground) * 16.0).floor() + 0.5) / 16.0;
    for volume in scene.query::<&mut VoxelVolume>() {
        volume.size.y = 400.0;
        volume.reach = 96.0;
        volume.ground = Some(VoxelGround { grass: 0.0, flowers: 0.0, ..VoxelGround::default() });
        volume.generator.as_mut().unwrap().floor = floor;
    }
    {
        let camera = scene.query::<(&Camera, &mut Transform)>().into_iter().next().unwrap().1;
        camera.position.y = world.height_at(-10.0, 0.0) - floor + 20.0;
        camera.rotation = Quat::from_rotation_y(90f32.to_radians()) * Quat::from_rotation_x(-25f32.to_radians());
    }
    let pixels = render(&mut renderer, &scene, 3);
    keep_image("a hill 360 m high.png", &pixels);
    let volume = scene.query_ref::<&VoxelVolume>().into_iter().next().unwrap().clone();
    // The summit's voxels, and the slope's halfway up, on the GPU as the CPU has them.
    let per = 16;
    for (x, z) in [(60.0f32, 0.0f32), (60.0 - 40.0, 0.0)] {
        let top = ((world.height_at(x, z) - floor) * per as f32) as i32;
        let low = [(x as i32) * per - 16, top - 40, (z as i32) * per - 16];
        let size = [32, 64, 32];
        let (_, kept, found) = gpu_against_cpu(&renderer, &scene, (low, size), &|_, _| false);
        let mut solid = vec![false; found.len()];
        voxear_render::VoxelSolids::of(&volume).unwrap().fill(low, size, &mut solid);
        // Every voxel the CPU has open to the air the GPU keeps, and the GPU keeps none where the CPU has air; the GPU
        // also keeps a row under its ground's top, hidden.
        let at = |x: i32, y: i32, z: i32| (x + size[0] * (y + size[1] * z)) as usize;
        let (mut missing, mut extra, mut open) = (0, 0, 0);
        for z in 1..size[2] - 1 {
            for y in 1..size[1] - 1 {
                for x in 1..size[0] - 1 {
                    let cpu = solid[at(x, y, z)];
                    let shown = cpu
                        && [(1, 0, 0), (-1, 0, 0), (0, 1, 0), (0, -1, 0), (0, 0, 1), (0, 0, -1)]
                            .iter()
                            .any(|&(dx, dy, dz)| !solid[at(x + dx, y + dy, z + dz)]);
                    let gpu = found[at(x, y, z)] != 0;
                    open += usize::from(shown);
                    missing += usize::from(shown && !gpu);
                    extra += usize::from(gpu && !cpu);
                }
            }
        }
        eprintln!(
            "at {x}, {z}, {} m up: {kept} kept, {open} open on the CPU, {missing} missing, {extra} over",
            top / per
        );
        assert!(open > 500, "the CPU's ground {} m up: {open} voxels open to the air", top / per);
        assert!(
            missing * 100 < open && extra * 100 < open,
            "the GPU's ground {} m up is the CPU's: {missing} missing, {extra} over",
            top / per
        );
    }
    // The CPU's ray from over the summit meets it where its ground is.
    let over = Vec3::new(60.0, 399.0, 0.0);
    let hit = voxear_render::voxel_raycast(&volume, Vec3::ZERO, over, -Vec3::Y, 400.0).expect("the summit");
    assert!(
        (hit.point.y - (summit - floor)).abs() < 0.2,
        "the ray meets the summit at {:.2}, not {:.2}",
        hit.point.y,
        summit - floor
    );
}

/// Rolling Hills seen from 14 m over (8, 8), with no grass, flowers or
/// trees, so the CPU and the GPU keep the same voxels.
fn bare_hills_view() -> World {
    let mut scene = generated_view(Arc::new(without_rivers(&starter("Rolling Hills"))), 8.0, 8.0, 14.0, 90.0);
    for volume in scene.query::<&mut VoxelVolume>() {
        volume.ground = Some(VoxelGround { grass: 0.0, flowers: 0.0, ..VoxelGround::default() });
    }
    scene
}

/// The mean colour of each 8×8 block of pixels: the tones a picture shows,
/// without the voxels' own grain.
fn tones(pixels: &[u8]) -> Vec<[i32; 3]> {
    let mut out = Vec::new();
    for by in 0..HEIGHT / 8 {
        for bx in 0..WIDTH / 8 {
            let mut sum = [0; 3];
            for y in by * 8..by * 8 + 8 {
                for x in bx * 8..bx * 8 + 8 {
                    let c = rgb_at(pixels, x, y);
                    (0..3).for_each(|i| sum[i] += c[i]);
                }
            }
            out.push(sum.map(|s| s / 64));
        }
    }
    out
}

#[test]
fn an_endless_volume_is_seen_past_its_reach_in_coarser_rings() {
    let Some(mut renderer) = renderer() else { return };
    // Full detail to 24 m alone, then with rings to 400 m, then full detail to 192 m with the same rings past it.
    let started = std::time::Instant::now();
    let near = render(&mut renderer, &far_view(24.0, 0.0, 12.0), 3);
    let near_bytes = renderer.stats().voxels.bytes;
    eprintln!("without rings: {:.1} s", started.elapsed().as_secs_f32());
    let ringed = render(&mut renderer, &far_view(24.0, 400.0, 12.0), 3);
    let ringed_bytes = renderer.stats().voxels.bytes;
    eprintln!("with rings: {:.1} s", started.elapsed().as_secs_f32());
    let detailed = render(&mut renderer, &far_view(192.0, 400.0, 12.0), 3);
    eprintln!("in full detail: {:.1} s", started.elapsed().as_secs_f32());
    keep_image("far without rings.png", &near);
    keep_image("far in rings.png", &ringed);
    keep_image("far in full detail.png", &detailed);
    eprintln!("{} MB without rings, {} MB with", near_bytes / 1_000_000, ringed_bytes / 1_000_000);
    // Ground, grass and leaves are green; the sky and the haze grey.
    let green = |pixels: &[u8]| {
        (HEIGHT / 3..HEIGHT)
            .step_by(4)
            .flat_map(|y| (0..WIDTH).step_by(4).map(move |x| (x, y)))
            .filter(|&(x, y)| {
                let [r, g, b] = rgb_at(pixels, x, y);
                g > r + 4 && g > b + 4
            })
            .count()
    };
    let (seen, ringed_seen, all) = (green(&near), green(&ringed), (HEIGHT * 2 / 3 / 4 * WIDTH / 4) as usize);
    eprintln!("ground in the lower two thirds: {seen} of {all} without rings, {ringed_seen} with");
    assert!(seen * 3 < all, "past 24 m there is nothing without rings: {seen} of {all}");
    assert!(ringed_seen * 2 > all && ringed_seen > seen * 10, "the rings carry the ground on: {ringed_seen} of {all}");
    // Where the rings stand in for full detail, within 192 m, its tones are near full detail's, and no line shows where
    // they meet: blocks of 8×8 pixels compared where full detail has ground.
    let reference = render(&mut renderer, &far_view(192.0, 0.0, 12.0), 3);
    keep_image("far in full detail alone.png", &reference);
    let (a, b, c) = (tones(&ringed), tones(&detailed), tones(&reference));
    let ground: Vec<usize> = (0..c.len()).filter(|&i| c[i][1] > c[i][2] + 4).collect();
    let differences: Vec<i32> =
        ground.iter().map(|&i| (0..3).map(|k| (a[i][k] - b[i][k]).abs()).max().unwrap()).collect();
    let mean = differences.iter().sum::<i32>() as f32 / differences.len() as f32;
    let far = differences.iter().filter(|&&d| d > 40).count();
    let average = |t: &[[i32; 3]]| {
        ground
            .iter()
            .fold([0; 3], |s, &i| [s[0] + t[i][0], s[1] + t[i][1], s[2] + t[i][2]])
            .map(|v| v / ground.len() as i32)
    };
    eprintln!(
        "tones against full detail over {} blocks of ground: mean {mean:.2}, {far} differ by over 40; average {:?} against {:?}",
        ground.len(),
        average(&a),
        average(&b)
    );
    assert!(mean < 20.0 && far * 10 < ground.len(), "the rings' tones are full detail's");
    assert!((0..3).all(|k| (average(&a)[k] - average(&b)[k]).abs() < 8), "and as bright and as green on average");
    // Moving the camera a tenth of a metre over the edge of a sector moves the full-detail window and the rings by a
    // sector: what changes then, against the same move within a sector, is what pops where the rings meet.
    let moved = |from: f32, renderer: &mut Renderer| {
        let mut scene = far_view(24.0, 400.0, 12.0);
        let camera = scene.query::<(&Camera, &mut Transform)>().into_iter().next().unwrap().1;
        camera.position.z = from - 0.05;
        let before = render(renderer, &scene, 3);
        let camera = scene.query::<(&Camera, &mut Transform)>().into_iter().next().unwrap().1;
        camera.position.z = from + 0.05;
        let after = render(renderer, &scene, 3);
        let changed = (0..HEIGHT)
            .flat_map(|y| (0..WIDTH).map(move |x| (x, y)))
            .filter(|&(x, y)| (0..3).any(|i| (rgb_at(&before, x, y)[i] - rgb_at(&after, x, y)[i]).abs() > 24))
            .count();
        (changed, before, after)
    };
    let (within, still_before, still_after) = moved(8.2, &mut renderer);
    keep_image("rings before within a sector.png", &still_before);
    keep_image("rings after within a sector.png", &still_after);
    let (over, before, after) = moved(8.0, &mut renderer);
    keep_image("rings before a sector.png", &before);
    keep_image("rings past a sector.png", &after);
    eprintln!("pixels changed moving 10 cm: {within} within a sector, {over} over the edge of one");
    assert!(over * 4 < within * 5, "nothing pops where the rings meet: {over} pixels change against {within}");
}

#[test]
fn a_ring_made_again_in_play_leaves_no_ground_empty_meanwhile() {
    // Looking down over Rolling Hills in rings, full detail to 48 m: each ring in turn made again from nothing, as when
    // its room runs short, and the frames after drawn at once. Until each column is made again the ring round it draws
    // there, so the ground stays whole; nothing shows the sky through it.
    let Some(mut renderer) = renderer() else { return };
    let mut scene = far_view(48.0, 400.0, 50.0);
    let made = render(&mut renderer, &scene, 3);
    keep_image("ring made again, before.png", &made);
    // The sky and the haze are smooth, bright and grey: blocks of 8×8 pixels all of a tone. The ground, grass,
    // flowers and leaves are not, coarse or fine.
    let sky = |pixels: &[u8]| {
        (0..HEIGHT / 8)
            .flat_map(|by| (0..WIDTH / 8).map(move |bx| (bx * 8, by * 8)))
            .filter(|&(x0, y0)| {
                let block: Vec<[i32; 3]> =
                    (0..8).flat_map(|y| (0..8).map(move |x| (x, y))).map(|(x, y)| rgb_at(pixels, x0 + x, y0 + y)).collect();
                let (low, high) = block.iter().fold((255, 0), |(low, high), c| {
                    (low.min(*c.iter().min().unwrap()), high.max(*c.iter().max().unwrap()))
                });
                low > 100 && high - low < 30
            })
            .count()
    };
    let open = sky(&made);
    let all = (HEIGHT / 8 * WIDTH / 8) as usize;
    assert!(open * 3 < all, "the ground fills most of the view: {open} of {all} blocks sky");
    let mut time = 10.0;
    for ring in 0..3 {
        renderer.make_voxel_ring_again(ring);
        let mut most = (0, 0);
        for frame in 0..12 {
            time += 1.0 / 60.0;
            // Moving a little, as in play.
            let camera = scene.query::<(&Camera, &mut Transform)>().into_iter().next().unwrap().1;
            camera.position.z += 0.1;
            renderer.render(&scene, time).expect("frame renders");
            let pixels = renderer.read_pixels().expect("pixels").2;
            let seen = sky(&pixels);
            if seen >= most.0 {
                most = (seen, frame);
                keep_image(&format!("ring {ring} made again, most sky.png"), &pixels);
            }
        }
        eprintln!("ring {ring} made again: sky at most {} of {all} (frame {}), {open} before", most.0, most.1);
        assert!(
            most.0 <= open + all / 100,
            "ring {ring} made again shows the sky through the ground: {} of {all}",
            most.0
        );
        render(&mut renderer, &scene, 3);
    }
}

#[test]
fn a_ball_carved_near_the_camera_shows_within_two_frames() {
    // Rolling Hills in rings, made: a ball carved out of the ground under the camera, as a brush's dab, is on the GPU
    // two frames later, its column made again before any other.
    let Some(mut renderer) = renderer() else { return };
    let mut scene = far_view(48.0, 400.0, 50.0);
    render(&mut renderer, &scene, 3);
    let entity = scene.query_ref::<(voxear_ecs::Entity, &VoxelVolume)>().into_iter().next().unwrap().0;
    // The top voxel of the ground under the camera, at (8, 8).
    let column: Vec<[i32; 3]> = (0..1024).map(|y| [128, y, 128]).collect();
    let (found, _) = renderer.voxels_on_gpu(entity, &column).unwrap().expect("an endless volume");
    let top = found.iter().rposition(|&place| place != 0).expect("ground under the camera") as i32;
    let middle = [128, top - 8, 128];
    let (before, _) = renderer.voxels_on_gpu(entity, &[middle]).unwrap().unwrap();
    assert_ne!(before[0], 0, "solid half a metre into the ground before");
    let at = Vec3::new(128.5, middle[1] as f32 + 0.5, 128.5) / 16.0;
    for volume in scene.query::<&mut VoxelVolume>() {
        volume.edits.push(VoxelEdit::ball(at, 1.0, None));
    }
    let mut time = 10.0;
    for _ in 0..2 {
        time += 1.0 / 60.0;
        renderer.render(&scene, time).expect("frame renders");
    }
    let (after, _) = renderer.voxels_on_gpu(entity, &[middle]).unwrap().unwrap();
    assert_eq!(after[0], 0, "carved out two frames later");
}

#[test]
fn an_endless_volume_flown_over_in_rings_is_drawn_the_same_made_beside_the_frames() {
    // Columns come into the rings' windows a few a frame at 30 m/s: made in the frames, or beside them and drawn from
    // the frame after, the ring round them drawn there until then. Frame by frame, the two flights look the same but
    // for where a column comes in a frame later.
    let (Some(within), Some(beside)) = (flown_over_in_rings(false), flown_over_in_rings(true)) else { return };
    let (worst, frame) = (0..within.len())
        .map(|k| {
            let apart = within[k].iter().zip(&beside[k]).filter(|(a, b)| a.abs_diff(**b) > 32).count();
            (apart as f32 / within[k].len() as f32, k)
        })
        .max_by(|a, b| a.0.total_cmp(&b.0))
        .unwrap();
    eprintln!("pixels apart made beside the frames and in them: {:.2}% at worst, frame {frame}", worst * 100.0);
    assert!(
        worst < 0.01,
        "drawn the same made beside the frames: {:.2}% of pixels apart at frame {frame}",
        worst * 100.0
    );
}

/// The brightness of every second pixel each way of each of 120 frames
/// flying at 30 m/s over Rolling Hills in rings, its columns made `beside`
/// the frames or in them: none without a GPU.
fn flown_over_in_rings(beside: bool) -> Option<Vec<Vec<u8>>> {
    let mut renderer = renderer()?;
    renderer.make_voxel_columns_beside(Some(beside));
    // Full detail to 234 m: a crown coming in a frame later at the edge of a finer window, as near as 117 m, covers
    // more of the picture than the 1% the two may differ by.
    let mut scene = far_view(234.0, 400.0, 30.0);
    render(&mut renderer, &scene, 3);
    let mut time = 1.0;
    let mut frames = Vec::new();
    for frame in 0..120 {
        let camera = scene.query::<(&Camera, &mut Transform)>().into_iter().next().unwrap().1;
        camera.position.z += 0.5;
        time += 1.0 / 60.0;
        renderer.render(&scene, time).expect("frame renders");
        let pixels = renderer.read_pixels().expect("pixels").2;
        let bright = (0..HEIGHT).step_by(2).flat_map(|y| (0..WIDTH).step_by(2).map(move |x| (x, y)));
        frames.push(bright.map(|(x, y)| (rgb_at(&pixels, x, y).iter().sum::<i32>() / 3) as u8).collect());
        if frame == 60 {
            keep_image(&format!("flown over in rings, made beside {beside}.png"), &pixels);
        }
    }
    Some(frames)
}

/// Rolling Hills with a hundred oaks and pines a hectare at 1920×1080,
/// full detail to 64 m, seen from over a hillside across the land: today's
/// view, and the same with rings to a kilometre and to two; then without
/// the trees. What it keeps,
/// how long its window takes to make, the least of 60 frames, and what
/// making columns costs flying over it.
#[test]
#[ignore]
fn measure_an_endless_volume_seen_far_in_rings() {
    let Ok(mut renderer) = Renderer::new_offscreen(1920, 1080, &RendererSettings::default()) else { return };
    let cases = [(0.0, true), (1024.0, true), (2048.0, true), (0.0, false), (2048.0, false)];
    for (distance, trees) in cases {
        let mut scene = far_view(64.0, distance, 6.0);
        for volume in scene.query::<&mut VoxelVolume>() {
            volume.trees = if trees { oaks_and_pines() } else { Vec::new() };
        }
        let started = std::time::Instant::now();
        renderer.render(&scene, 0.0).unwrap();
        assert!(renderer.make_voxel_volumes(&scene, std::time::Duration::from_secs(120)).unwrap());
        let window = started.elapsed().as_secs_f32();
        let mut least: std::collections::BTreeMap<String, f32> = Default::default();
        let mut frame = f32::MAX;
        for i in 0..90 {
            renderer.render(&scene, i as f32 / 60.0).unwrap();
            if i >= 30 {
                for (pass, ms) in renderer.timings() {
                    if pass.contains("oxel") {
                        let kept = least.entry(pass.clone()).or_insert(f32::MAX);
                        *kept = kept.min(*ms);
                    }
                }
                frame = frame.min(renderer.gpu_frame_ms());
            }
        }
        let name = format!("seen to {distance} m{}", if trees { "" } else { " without trees" });
        eprintln!("{name}: window made in {window:.2} s, {} MB", renderer.stats().voxels.bytes / 1_000_000);
        eprintln!("{name}: still view, least of 60: frame {frame:.2} ms, {least:?}");
        let pixels = renderer.read_pixels().expect("pixels").2;
        if let Ok(dir) = std::env::var("VOXEAR_TEST_OUTPUT") {
            let file = std::fs::File::create(std::path::Path::new(&dir).join(format!("{name}.png"))).unwrap();
            let mut encoder = png::Encoder::new(file, 1920, 1080);
            encoder.set_color(png::ColorType::Rgba);
            encoder.write_header().unwrap().write_image_data(&pixels).unwrap();
        }
        // Flying along x at 10 m/s for nine seconds: every making pass of a frame, the rings' included.
        let mut making = Vec::new();
        for i in 0..540 {
            let camera = scene.query::<(&Camera, &mut Transform)>().into_iter().next().unwrap().1;
            camera.position.x += 10.0 / 60.0;
            renderer.render(&scene, 2.0 + i as f32 / 60.0).unwrap();
            let ms: f32 =
                renderer.timings().iter().filter(|(pass, _)| pass == "Voxel world making").map(|(_, ms)| ms).sum();
            if ms > 0.0 {
                making.push(ms);
            }
        }
        making.sort_by(f32::total_cmp);
        if !making.is_empty() {
            eprintln!(
                "{name}: flying, making on {} of 540 frames: median {:.2} ms, least {:.2}, most {:.2}",
                making.len(),
                making[making.len() / 2],
                making[0],
                making[making.len() - 1]
            );
        }
    }
}

#[test]
fn an_endless_volumes_boxes_banks_areas_covers_and_fitted_prints_are_the_cpus_to_the_voxel() {
    let Some(mut renderer) = renderer() else { return };
    let mut scene = bare_hills_view();
    let volume = scene.query::<&VoxelVolume>().into_iter().next().unwrap().clone();
    let ground = |x: f32, z: f32| {
        voxear_render::voxel_raycast(&volume, Vec3::ZERO, Vec3::new(x, 47.0, z), -Vec3::Y, 60.0).expect("the ground").point
    };
    let turn = |degrees: f32| Quat::from_rotation_y(degrees.to_radians());
    // A hut 3 m a side and 2.5 m tall, a voxel's shell with a door, its origin at the middle of its foot.
    let hut = VoxelPrint::from_voxels([48, 40, 48], 16, Vec3::new(24.0, 0.0, 24.0), vec![[180, 150, 110, 255], [90, 60, 40, 255]], VoxelPrintSettings::default(), |c| {
        let wall = c[0] == 0 || c[0] == 47 || c[2] == 0 || c[2] == 47;
        let door = c[2] == 0 && (20..28).contains(&c[0]) && c[1] < 30;
        if c[1] == 39 { 2 } else if wall && !door { 1 } else { 0 }
    });
    let l_shape = vec![[1.0, 9.0], [7.0, 9.0], [7.0, 12.0], [4.0, 12.0], [4.0, 15.0], [1.0, 15.0]];
    let plot = ground(4.0, 12.0).y;
    let edits = vec![
        VoxelEdit::boxed(ground(4.0, 4.0), Vec3::new(3.0, 0.5, 2.0), turn(20.0), Some(VoxelMaterial::Cobbles)).clearing(1.5),
        VoxelEdit::ramp(ground(12.0, 3.0) - Vec3::Y, Vec3::new(2.0, 1.5, 4.0), turn(-30.0), Some(VoxelMaterial::Dirt)),
        VoxelEdit::area(l_shape, plot - 0.5, plot + 0.25, Some(VoxelMaterial::Flagstones)).clearing(2.0),
        VoxelEdit::cover(vec![[10.0, 10.0], [15.0, 10.5], [14.5, 15.0], [10.5, 14.0]], 0.25, Some(VoxelMaterial::Bricks)).clearing(0.5),
        VoxelEdit::printed(Arc::new(hut), ground(8.0, 20.0), turn(12.0)).fitted(Some(VoxelMaterial::Ashlar)),
        VoxelEdit::boxed(ground(16.0, 16.0), Vec3::new(2.0, 1.0, 2.0), Quat::IDENTITY, Some(VoxelMaterial::Planks)).tinted(Some([200, 60, 60])),
        VoxelEdit::boxed(ground(3.0, 18.0) - Vec3::Y * 3.0, Vec3::new(3.0, 2.5, 3.0), turn(45.0), None),
    ];
    scene.query::<&mut VoxelVolume>().into_iter().next().unwrap().edits = VoxelEdits::from(edits.clone());
    let pixels = render(&mut renderer, &scene, 3);
    keep_image("shaped edits from above.png", &pixels);
    let volume = scene.query::<&VoxelVolume>().into_iter().next().unwrap().clone();
    let voxel = 1.0 / 16.0;
    let mut wrong = Vec::new();
    for (i, edit) in edits.iter().enumerate() {
        let (least, most) = edit.reach();
        let least = if least.y < -1000.0 { Vec3::new(least.x, 18.0, least.z) } else { least };
        let most = if most.y > 1000.0 { Vec3::new(most.x, 30.0, most.z) } else { most };
        let low = (least / voxel).floor().as_ivec3() - 3;
        let high = (most / voxel).ceil().as_ivec3() + 3;
        let size = (high - low).to_array();
        let reaches = |c: voxear_core::math::IVec3, ground: i32| edit.held(c, voxel, ground) != voxear_render::VoxelHeld::Not;
        let (differ, kept, _) = gpu_against_cpu(&renderer, &scene, (low.to_array(), size), &reaches);
        let count = (size[0] * size[1] * size[2]) as usize;
        eprintln!("edit {i}: {differ} of {count} voxels differ, {kept} kept");
        assert!(kept > 100, "edit {i}: the GPU keeps its voxels: {kept}");
        if differ != 0 {
            wrong.push((i, differ));
        }
    }
    assert!(wrong.is_empty(), "the GPU's voxels are the CPU's but for edits (edit, voxels): {wrong:?}");
    // The cobbled box's top, seen: its stones' three shades and their joints, and nothing else.
    let entity = scene.query_ref::<(voxear_ecs::Entity, &VoxelVolume)>().into_iter().next().unwrap().0;
    let colours_at = |cells: &[[i32; 3]]| {
        let (found, palette) = renderer.voxels_on_gpu(entity, cells).unwrap().unwrap();
        found.into_iter().filter(|&m| m != 0).map(|m| palette[m as usize - 1]).collect::<Vec<_>>()
    };
    let top = |at: Vec3, height: f32| {
        let y = ((at.y + height) / voxel).floor() as i32 - 1;
        let middle = (at / voxel).as_ivec3();
        (-8..8).flat_map(move |dz| (-8..8).map(move |dx| [middle.x + dx, y, middle.z + dz])).collect::<Vec<_>>()
    };
    let cobbles = colours_at(&top(edits[0].at(), 0.5));
    let paving = &voxear_render::VOXEL_PAVING_COLORS;
    assert!(cobbles.len() == 256, "the box's top is all there: {}", cobbles.len());
    assert!(cobbles.iter().all(|c| paving[..4].contains(c)), "cobbles' colours: {cobbles:?}");
    assert!(cobbles.contains(&paving[3]), "with joints between the stones");
    assert!((0..3).filter(|&k| cobbles.contains(&paving[k])).count() >= 2, "in more than one shade");
    // The tinted planks: their average the tint's.
    let planks = colours_at(&top(edits[5].at(), 1.0));
    assert!(planks.len() == 256);
    let mean = [0, 1, 2].map(|i| planks.iter().map(|c| f32::from(c[i])).sum::<f32>() / planks.len() as f32);
    assert!(mean[0] > 150.0 && mean[1] < 90.0 && mean[2] < 90.0, "red planks: {mean:?}");
    // Over the street's level the L is cleared two metres; under it, flagstones.
    let _ = volume;
}

#[test]
fn prints_turned_off_the_quarter_turns_where_the_world_is_below_nothing_are_the_cpus_to_the_voxel() {
    // Where the world's places are below nothing, a print's own voxel is found rounding down numbers below nothing: the
    // GPU's shift in place of division must round them as the CPU's division does, to the voxel.
    let Some(mut renderer) = renderer() else { return };
    let mut scene = generated_view(Arc::new(without_rivers(&starter("Rolling Hills"))), -8.0, -8.0, 14.0, 90.0);
    for volume in scene.query::<&mut VoxelVolume>() {
        volume.ground = Some(VoxelGround { grass: 0.0, flowers: 0.0, ..VoxelGround::default() });
    }
    let volume = scene.query::<&VoxelVolume>().into_iter().next().unwrap().clone();
    let ground = |x: f32, z: f32| {
        voxear_render::voxel_raycast(&volume, Vec3::ZERO, Vec3::new(x, 47.0, z), -Vec3::Y, 60.0)
            .expect("the ground")
            .point
    };
    // A post a voxel thick on a slab, and a crate of voxels twice the world's, each turned a little every way.
    let post = VoxelPrint::from_voxels(
        [16, 32, 16],
        16,
        Vec3::new(8.0, 0.0, 8.0),
        vec![[120, 90, 60, 255]],
        VoxelPrintSettings::default(),
        |c| u8::from(c[1] < 2 || (c[0] == 8 && c[2] == 8)),
    );
    let crate_of = VoxelPrint::from_voxels(
        [12, 8, 8],
        8,
        Vec3::new(6.0, 0.0, 4.0),
        vec![[200, 40, 30, 255]],
        VoxelPrintSettings::default(),
        |_| 1,
    );
    let turned = |x: f32, y: f32, z: f32| {
        Quat::from_euler(voxear_core::math::EulerRot::YXZ, y.to_radians(), x.to_radians(), z.to_radians())
    };
    let edits = vec![
        VoxelEdit::printed(Arc::new(post), ground(-10.0, -6.0), turned(7.0, 37.0, -5.0)),
        VoxelEdit::printed(Arc::new(crate_of), ground(-5.0, -11.0), turned(-3.0, -61.0, 9.0)),
    ];
    scene.query::<&mut VoxelVolume>().into_iter().next().unwrap().edits = VoxelEdits::from(edits.clone());
    let pixels = render(&mut renderer, &scene, 3);
    keep_image("turned prints below nothing from above.png", &pixels);
    let voxel = 1.0 / 16.0;
    for (i, edit) in edits.iter().enumerate() {
        let (least, most) = edit.reach();
        let low = (least / voxel).floor().as_ivec3() - 3;
        let high = (most / voxel).ceil().as_ivec3() + 3;
        assert!(high.x < 0 && high.z < 0, "edit {i} lies where the world is below nothing: {low} to {high}");
        let size = (high - low).to_array();
        let reaches =
            |c: voxear_core::math::IVec3, ground: i32| edit.held(c, voxel, ground) != voxear_render::VoxelHeld::Not;
        let (differ, kept, _) = gpu_against_cpu(&renderer, &scene, (low.to_array(), size), &reaches);
        assert!(kept > 100, "edit {i}: the GPU keeps its voxels: {kept}");
        // A voxel of the ground beside its foot may be a voxel higher on the one than the other, as the ground is in a
        // few places where no edit reaches; rounded the wrong way, a print would be apart along whole faces.
        assert!(differ <= 4, "edit {i}: {differ} voxels the GPU has otherwise than the CPU");
    }
}

#[test]
fn voxels_dug_and_placed_one_at_a_time_are_the_cpus_and_go_over_the_edits() {
    let Some(mut renderer) = renderer() else { return };
    let mut scene = bare_hills_view();
    let volume = scene.query::<&VoxelVolume>().into_iter().next().unwrap().clone();
    let ground = voxear_render::voxel_raycast(&volume, Vec3::ZERO, Vec3::new(8.0, 47.0, 8.0), -Vec3::Y, 60.0).unwrap().point;
    let top = (ground * 16.0).floor().as_ivec3() - voxear_core::math::IVec3::Y;
    // A box of ashlar, a trench dug a voxel wide through it and the ground, and a wall of red bricks built in it.
    let slab = VoxelEdit::boxed(ground, Vec3::new(3.0, 0.5, 3.0), Quat::IDENTITY, Some(VoxelMaterial::Ashlar));
    let mut changes = voxear_render::VoxelChanges::default();
    let red = voxear_render::VoxelKind { material: VoxelMaterial::Bricks, tint: Some([200, 40, 40]), anchored: false };
    for x in -24..24 {
        for y in -6..9 {
            changes.set(top + voxear_core::math::IVec3::new(x, y, 0), None);
        }
    }
    for x in -6..6 {
        for y in 9..20 {
            changes.set(top + voxear_core::math::IVec3::new(x, y, 3), Some(red));
        }
    }
    {
        let volumes = scene.query::<&mut VoxelVolume>();
        let volume = volumes.into_iter().next().unwrap();
        volume.edits = VoxelEdits::from(vec![slab]);
        volume.changes = Arc::new(changes);
    }
    let pixels = render(&mut renderer, &scene, 3);
    keep_image("voxels dug and placed from above.png", &pixels);
    let low = (top - voxear_core::math::IVec3::new(30, 10, 30)).to_array();
    let made = scene.query::<&VoxelVolume>().into_iter().next().unwrap().clone();
    let reaches = |c: voxear_core::math::IVec3, ground: i32| {
        made.changes.get(c).is_some() || made.edits[0].held(c, 1.0 / 16.0, ground) != voxear_render::VoxelHeld::Not
    };
    let (differ, kept, found) = gpu_against_cpu(&renderer, &scene, (low, [60, 40, 60]), &reaches);
    eprintln!("{differ} differ, {kept} kept");
    assert_eq!(differ, 0, "the GPU's voxels are the CPU's");
    // The trench is open through the slab, and the wall stands red.
    let entity = scene.query_ref::<(voxear_ecs::Entity, &VoxelVolume)>().into_iter().next().unwrap().0;
    let (_, palette) = renderer.voxels_on_gpu(entity, &[]).unwrap().unwrap();
    let at = |c: voxear_core::math::IVec3| {
        let d = c - IVec3::from(low);
        found[(d.x + 60 * (d.y + 40 * d.z)) as usize]
    };
    use voxear_core::math::IVec3;
    assert_eq!(at(top + IVec3::new(0, 4, 0)), 0, "dug through the slab");
    let wall = at(top + IVec3::new(0, 19, 3));
    assert!(wall != 0, "the wall's top");
    let [r, g, b, _] = palette[wall as usize - 1];
    // A brick's shade or its joint's, both in the red tint.
    assert!(r > 150 && r > g + 100 && r > b + 100, "red bricks: {r} {g} {b}");
}

#[test]
fn sixty_kinds_of_building_each_keep_their_own_colours() {
    let Some(mut renderer) = renderer() else { return };
    let mut scene = bare_hills_view();
    let volume = scene.query::<&VoxelVolume>().into_iter().next().unwrap().clone();
    // A house a metre and a half a side, sixteen colours in stripes, printed in sixty tints in a square round the camera.
    let colours: Vec<[u8; 4]> = (0..16u8).map(|k| [80 + k * 8, 120 - k * 4, 60 + k * 5, 255]).collect();
    let house = Arc::new(VoxelPrint::from_voxels([24, 24, 24], 16, Vec3::new(12.0, 0.0, 12.0), colours.clone(), VoxelPrintSettings::default(), |c| {
        (c[0] % 16) as u8 + 1
    }));
    let mut edits = Vec::new();
    let mut placed = Vec::new();
    for k in 0..60u32 {
        let (x, z) = ((k % 8) as f32 * 2.0 - 0.0, (k / 8) as f32 * 2.0 - 0.0);
        let at = voxear_render::voxel_raycast(&volume, Vec3::ZERO, Vec3::new(x, 47.0, z), -Vec3::Y, 60.0).unwrap().point;
        let tint = [(k * 37 % 200 + 40) as u8, (k * 91 % 200 + 40) as u8, (k * 53 % 200 + 40) as u8];
        edits.push(VoxelEdit::printed(house.clone(), at, Quat::IDENTITY).tinted(Some(tint)));
        placed.push((at, tint));
    }
    scene.query::<&mut VoxelVolume>().into_iter().next().unwrap().edits = VoxelEdits::from(edits);
    let pixels = render(&mut renderer, &scene, 3);
    keep_image("sixty tints from above.png", &pixels);
    let entity = scene.query_ref::<(voxear_ecs::Entity, &VoxelVolume)>().into_iter().next().unwrap().0;
    let mean = [0, 1, 2].map(|i| colours.iter().map(|c| f32::from(c[i])).sum::<f32>() / 16.0);
    let mut wrong = 0;
    let mut looked = 0;
    let edits = scene.query::<&VoxelVolume>().into_iter().next().unwrap().edits.clone();
    for (edit, (at, tint)) in edits.iter().zip(&placed) {
        // The house's roof, all of its sixteen stripes, each its colour in the house's tint, as the CPU says it is.
        let middle = (*at * 16.0).floor().as_ivec3();
        let cells: Vec<[i32; 3]> = (-13..13).flat_map(|dx| (20..26).map(move |dy| [middle.x + dx, middle.y + dy, middle.z])).collect();
        let (found, palette) = renderer.voxels_on_gpu(entity, &cells).unwrap().unwrap();
        for (cell, place) in cells.iter().zip(found) {
            let voxear_render::VoxelHeld::Colour(index) = edit.held(voxear_core::math::IVec3::from(*cell), 1.0 / 16.0, -1000) else { continue };
            if place == 0 {
                continue;
            }
            let colour = colours[usize::from(index) - 1];
            let want = [0, 1, 2].map(|i| (f32::from(colour[i]) / mean[i] * f32::from(tint[i])).round().clamp(0.0, 255.0) as u8);
            looked += 1;
            if palette[place as usize - 1][..3] != want {
                wrong += 1;
            }
        }
    }
    assert!(looked > 60 * 20, "the roofs are seen: {looked}");
    eprintln!("{wrong} of {looked} roof voxels not in their own colour");
    assert_eq!(wrong, 0, "every house in its own colours");
}

#[test]
fn a_column_takes_over_a_thousand_edits_as_the_cpu_does() {
    let Some(mut renderer) = renderer() else { return };
    let mut scene = bare_hills_view();
    let volume = scene.query::<&VoxelVolume>().into_iter().next().unwrap().clone();
    let ground = voxear_render::voxel_raycast(&volume, Vec3::ZERO, Vec3::new(6.0, 47.0, 6.0), -Vec3::Y, 60.0).unwrap().point;
    // A stepped pyramid of 1,330 slabs a quarter of a metre a side and an eighth tall, in one column of 4 m.
    let mut edits = Vec::new();
    for layer in 0..12 {
        let side = 19 - layer;
        for k in 0..side * 7 {
            let (i, j) = (k % side, k / side);
            let at = Vec3::new(4.25 + i as f32 * 0.17 + layer as f32 * 0.08, ground.y + layer as f32 * 0.125, 4.25 + j as f32 * 0.4);
            let material = [VoxelMaterial::Ashlar, VoxelMaterial::Bricks, VoxelMaterial::Cobbles][(layer + k) as usize % 3];
            edits.push(VoxelEdit::boxed(at, Vec3::new(0.25, 0.125, 0.25), Quat::IDENTITY, Some(material)));
        }
    }
    let count = edits.len();
    assert!(count > 1024, "{count} edits");
    scene.query::<&mut VoxelVolume>().into_iter().next().unwrap().edits = VoxelEdits::from(edits);
    render(&mut renderer, &scene, 3);
    let low = ((Vec3::new(4.0, ground.y, 4.0) * 16.0).floor().as_ivec3() - 4).to_array();
    let made = scene.query::<&VoxelVolume>().into_iter().next().unwrap().edits.clone();
    let boxes: Vec<(Vec3, Vec3)> = made.iter().map(|edit| edit.reach()).collect();
    let reaches = |c: voxear_core::math::IVec3, ground: i32| {
        let p = (c.as_vec3() + 0.5) / 16.0;
        made.iter().zip(&boxes).any(|(edit, (least, most))| {
            p.cmpge(*least).all() && p.cmple(*most).all() && edit.held(c, 1.0 / 16.0, ground) != voxear_render::VoxelHeld::Not
        })
    };
    let (differ, kept, _) = gpu_against_cpu(&renderer, &scene, (low, [72, 36, 72]), &reaches);
    eprintln!("{count} edits: {differ} voxels differ, {kept} kept");
    assert!(kept > 1000);
    assert_eq!(differ, 0, "every edit drawn as the CPU finds it");
}

#[test]
fn an_endless_volumes_ground_far_from_its_obj_is_drawn_as_near_it() {
    // 34 km out, and 64 km: past the far corner of a world 51 km a side from its middle.
    far_from_its_obj(24000.0, 48.0);
    far_from_its_obj(45000.0, 720.0);
}

/// The same ground seen `far` metres along X and Z from the volume's Obj,
/// and with the volume's Obj under the camera and its offset there, in a
/// volume `tall` metres tall.
fn far_from_its_obj(far: f32, tall: f32) {
    let Some(mut far_renderer) = renderer() else { return };
    let world = Arc::new(without_rivers(&starter("Rolling Hills")));
    let mut scene = generated_view(world.clone(), far + 8.0, far + 8.0, 6.0, 25.0);
    let taller = |scene: &mut World| {
        for volume in scene.query::<&mut VoxelVolume>() {
            volume.size.y = tall;
        }
    };
    taller(&mut scene);
    let made = render(&mut far_renderer, &scene, 3);
    keep_image(&format!("far from its obj {far}.png"), &made);
    drop(far_renderer);
    let Some(mut near_renderer) = renderer() else { return };
    let ground = world.height_at(far + 8.0, far + 8.0);
    scene = generated_view(world, 8.0, 8.0, 6.0, 25.0);
    for volume in scene.query::<&mut VoxelVolume>() {
        let generator = volume.generator.as_mut().unwrap();
        generator.at = [far, far];
        generator.floor = ground - 24.0;
    }
    taller(&mut scene);
    let near = render(&mut near_renderer, &scene, 3);
    keep_image(&format!("near its obj {far}.png"), &near);
    // Grass and flowers are placed by the voxel's place in the generator's world, which the offset moves, so the two
    // are not the same pixel for pixel: the ground's shading is the same over squares of 20 pixels, within what the
    // light through the blades and flowers varies with where they stand (two placements near the Obj differ as much),
    // and a streaked picture has many more pixels the same as the one beside them than as the one under them.
    let block = |pixels: &[u8], bx: u32, by: u32| {
        let mut sum = [0i32; 3];
        for y in by * 20..by * 20 + 20 {
            for x in bx * 20..bx * 20 + 20 {
                let c = rgb_at(pixels, x, y);
                (0..3).for_each(|i| sum[i] += c[i]);
            }
        }
        sum.map(|s| s / 400)
    };
    let blocks = (0..HEIGHT / 20).flat_map(|by| (0..WIDTH / 20).map(move |bx| (bx, by)));
    let differ = blocks
        .filter(|&(bx, by)| {
            let (a, b) = (block(&made, bx, by), block(&near, bx, by));
            (0..3).any(|i| (a[i] - b[i]).abs() > 18)
        })
        .count();
    let runs = |pixels: &[u8]| {
        let same = |a: [i32; 3], b: [i32; 3]| (0..3).all(|i| (a[i] - b[i]).abs() <= 2);
        let (mut across, mut down) = (0, 0);
        for y in 180..HEIGHT - 1 {
            for x in 0..WIDTH - 1 {
                across += usize::from(same(rgb_at(pixels, x, y), rgb_at(pixels, x + 1, y)));
                down += usize::from(same(rgb_at(pixels, x, y), rgb_at(pixels, x, y + 1)));
            }
        }
        across as f32 / down.max(1) as f32
    };
    let (far_runs, near_runs) = (runs(&made), runs(&near));
    eprintln!("{differ} of 576 squares differ; across over down {far_runs:.2} far, {near_runs:.2} near");
    assert!(differ * 8 < 576, "{differ} squares of 20 pixels differ from the ground drawn near its Obj");
    assert!(far_runs < near_runs * 1.2, "streaked: {far_runs:.2} pixels the same across for each down, {near_runs:.2} near");
}

#[test]
fn trees_felled_are_gone_over_their_stumps_on_the_gpu_as_on_the_cpu_and_cut_grass_fades() {
    let Some(mut renderer) = renderer() else { return };
    let hills = Arc::new(without_rivers(&starter("Rolling Hills")));
    let mut trees = oaks_and_pines();
    for kind in &mut trees {
        (kind.wood, kind.leaves) = ([40, 40, 230], [230, 40, 40]);
    }
    let mut scene = generated_view(hills, 8.0, 8.0, 20.0, 90.0);
    {
        let mut volumes = scene.query::<&mut VoxelVolume>();
        let volume = volumes.into_iter().next().unwrap();
        volume.trees = trees;
        let ground = volume.ground.as_mut().unwrap();
        (ground.flowers, ground.grass) = (0.0, 1.0);
    }
    scene.spawn((WindZone { strength: 0.0, ..WindZone::default() }, Transform::default()));
    let before = render(&mut renderer, &scene, 3);
    keep_image("felling before.png", &before);
    let (entity, volume) = scene
        .query_ref::<(voxear_ecs::Entity, &VoxelVolume)>()
        .into_iter()
        .map(|(entity, volume)| (entity, volume.clone()))
        .next()
        .unwrap();
    // Every tree in view cut through its trunk, a little over the ground.
    let trunks = voxear_render::voxel_tree_trunks(&volume, Vec3::new(-14.0, 0.0, -4.0), Vec3::new(30.0, 0.0, 20.0));
    assert!(trunks.len() >= 3, "trees to fell: {}", trunks.len());
    // And a ball of grass cut beside each, the blades over the ground's top at its middle counted before and after.
    let solids = voxear_render::VoxelSolids::of(&volume).unwrap();
    let mown: Vec<Vec3> = trunks
        .iter()
        .map(|trunk| {
            let at = *trunk + Vec3::new(2.5, 0.0, 0.0);
            let h = solids.heights([(at.x * 16.0).floor() as i32, (at.z * 16.0).floor() as i32], [1, 1])[0];
            Vec3::new(at.x, (h + 1) as f32 / 16.0, at.z)
        })
        .collect();
    let blades_at = |renderer: &Renderer, solids: &voxear_render::VoxelSolids| {
        let mut blades = 0;
        for at in &mown {
            let c = (*at * 16.0).floor().as_ivec3();
            for column in [[c.x, c.z], [c.x + 3, c.z], [c.x, c.z + 3], [c.x - 3, c.z - 3]] {
                let h = solids.heights(column, [1, 1])[0];
                let cells: Vec<[i32; 3]> = (1..12).map(|dy| [column[0], h + dy, column[1]]).collect();
                let (found, _) = renderer.voxels_on_gpu(entity, &cells).unwrap().expect("an endless volume");
                blades += found.iter().filter(|&&m| m != 0).count();
            }
        }
        blades
    };
    let blades_before = blades_at(&renderer, &solids);
    let mut cut = volume.clone();
    let mut pieces = 0;
    let started = std::time::Instant::now();
    for trunk in &trunks {
        let (changes, done) = voxear_render::voxel_cut(&cut, &voxear_render::VoxelCut::Ball { at: *trunk + Vec3::Y * 1.2, radius: 0.8 });
        pieces += done.pieces.len();
        cut.changes = Arc::new(changes);
    }
    let felling = started.elapsed();
    for at in &mown {
        let (changes, _) = voxear_render::voxel_cut(&cut, &voxear_render::VoxelCut::Ball { at: *at, radius: 0.6 });
        cut.changes = Arc::new(changes);
    }
    eprintln!("{} trees felled in {pieces} pieces, in {felling:?}", trunks.len());
    // Where two trees grow into each other, one may hold the other up.
    assert!(pieces * 10 >= trunks.len() * 8, "most come loose: {pieces} pieces of {} trees", trunks.len());
    // And a slice a quarter of a metre over the ground beside each, the other way: stubble under it.
    let stubble: Vec<Vec3> = mown.iter().map(|at| *at - Vec3::new(5.0, 0.0, 0.0)).collect();
    for at in &stubble {
        let h = solids.heights([(at.x * 16.0).floor() as i32, (at.z * 16.0).floor() as i32], [1, 1])[0];
        let slice = voxear_render::VoxelCut::Slice { at: Vec3::new(at.x, (h + 1) as f32 / 16.0 + 0.25, at.z), across: Vec3::Y, radius: 0.6 };
        let (changes, _) = voxear_render::voxel_cut(&cut, &slice);
        cut.changes = Arc::new(changes);
    }
    *scene.query::<&mut VoxelVolume>().into_iter().next().unwrap() = cut.clone();
    let after = render(&mut renderer, &scene, 3);
    keep_image("felling after.png", &after);
    let leaves = |pixels: &[u8]| {
        (0..HEIGHT)
            .step_by(2)
            .flat_map(|y| (0..WIDTH).step_by(2).map(move |x| (x, y)))
            .filter(|&(x, y)| {
                let [r, g, b] = rgb_at(pixels, x, y).map(|c| c as f32);
                r / (r + g + b).max(1.0) > 0.5
            })
            .count()
    };
    let (were, are) = (leaves(&before), leaves(&after));
    eprintln!("leaves at {were} pixels before, {are} after");
    assert!(are * 2 < were, "the felled trees' crowns are gone: {are} of {were}");
    // Up each trunk: its stump under the cut on the GPU and the CPU, nothing of it over the cut on either; and the
    // grass about it, which was cut, is gone.
    let solids = voxear_render::VoxelSolids::of(&cut).unwrap();
    let (mut agree, mut all, mut stumps) = (0, 0, 0);
    for trunk in &trunks {
        let c = (*trunk * 16.0).floor().as_ivec3();
        let cells: Vec<[i32; 3]> = (-2..80).map(|dy| [c.x, c.y + dy, c.z]).collect();
        let (found, _) = renderer.voxels_on_gpu(entity, &cells).unwrap().expect("an endless volume");
        let mut solid = vec![false; cells.len()];
        solids.fill([c.x, c.y - 2, c.z], [1, cells.len() as i32, 1], &mut solid);
        for (i, (&gpu, &cpu)) in found.iter().zip(&solid).enumerate() {
            all += 1;
            agree += usize::from((gpu != 0) == cpu);
            if i >= 2 && i < 6 && gpu != 0 {
                stumps += 1;
            }
        }
    }
    let blades = blades_at(&renderer, &solids);
    // Under the slice the blades stand four voxels tall at most; nothing over that.
    let (mut short, mut over) = (0, 0);
    for at in &stubble {
        let c = (*at * 16.0).floor().as_ivec3();
        let h = solids.heights([c.x, c.z], [1, 1])[0];
        let cells: Vec<[i32; 3]> = (1..12).map(|dy| [c.x, h + dy, c.z]).collect();
        let (found, _) = renderer.voxels_on_gpu(entity, &cells).unwrap().expect("an endless volume");
        short += found[..4].iter().filter(|&&m| m != 0).count();
        over += found[4..].iter().filter(|&&m| m != 0).count();
    }
    eprintln!("stubble: {short} voxels under the slice, {over} over it");
    assert!(short > 0 && over == 0, "the slice leaves stubble: {short} under, {over} over");
    eprintln!("{agree} of {all} voxels up the trunks agree; {stumps} stump voxels; {blades_before} blade voxels, {blades} left");
    assert!(blades_before > mown.len() * 4, "grass grew there: {blades_before}");
    assert!(agree * 100 >= all * 97, "the GPU's felled trees are the CPU's: {agree} of {all}");
    assert!(stumps * 2 >= trunks.len() * 4, "the stumps stand: {stumps}");
    assert_eq!(blades, 0, "the cut grass is gone");
}

#[test]
fn a_volume_is_turned_with_its_obj_its_voxels_lit_and_shadowing_as_they_lie() {
    let Some(mut renderer) = renderer() else { return };
    // Turned a third of the way round the up axis about its middle: the field from above is the same field, its
    // pillar's top red where it was and its shadow still to the east, as the sun is where it was.
    let mut world = field(false);
    let turn = Quat::from_rotation_y(30f32.to_radians());
    for (_, place) in world.query::<(&VoxelVolume, &mut Transform)>() {
        place.rotation = turn;
        place.position = Vec3::new(8.0, 0.0, 8.0) - turn * Vec3::new(8.0, 0.0, 8.0);
    }
    let pixels = render(&mut renderer, &world, 4);
    keep_image("voxel field turned.png", &pixels);
    check_field(&pixels);
    // The volume's square turned too: its corner, unturned on the ground, is sky now, and ground lies past its old side.
    let at = |x: f32, z: f32| {
        let (px, py) = from_above(20.0, x, z);
        rgb_at(&pixels, px.min(WIDTH - 1), py.min(HEIGHT - 1))
    };
    let green = |[r, g, b]: [i32; 3]| g > r + 20 && g > b + 20;
    assert!(!green(at(0.5, 0.5)), "the unturned corner is not ground now: {:?}", at(0.5, 0.5));
    assert!(green(at(8.0, -1.0)), "the turned square reaches past the old side: {:?}", at(8.0, -1.0));

    // A pillar tipped over onto its side by turning its volume a quarter round Z: red along X, a metre wide.
    let mut world = field(false);
    let tipped = Quat::from_rotation_z(std::f32::consts::FRAC_PI_2);
    for (volume, place) in world.query::<(&mut VoxelVolume, &mut Transform)>() {
        volume.ground = None;
        place.rotation = tipped;
        // The pillar's foot (8, 1, 8) of the volume lies at (9, 1, 8) of the world.
        place.position = Vec3::new(9.0, 1.0, 8.0) - tipped * Vec3::new(8.0, 1.0, 8.0);
    }
    let pixels = render(&mut renderer, &world, 4);
    keep_image("voxel pillar tipped.png", &pixels);
    let red = |x: f32, z: f32| {
        let (px, py) = from_above(20.0, x, z);
        let [r, g, b] = rgb_at(&pixels, px, py);
        r > g * 2 && r > b * 2 && r > 40
    };
    for x in [6.5, 7.5, 8.5] {
        assert!(red(x, 8.0), "the tipped pillar lies along X at {x}");
    }
    assert!(!red(8.0, 6.0) && !red(8.0, 10.0) && !red(4.0, 8.0), "and is a metre wide, three long");
}

#[test]
fn a_house_blown_in_is_drawn_as_the_cpu_finds_it_after_what_came_loose_was_dug_out() {
    use voxear_core::math::IVec3;
    let Some(mut renderer) = renderer() else { return };
    let mut scene = bare_hills_view();
    let volume = scene.query::<&VoxelVolume>().into_iter().next().unwrap().clone();
    let ground = voxear_render::voxel_raycast(&volume, Vec3::ZERO, Vec3::new(8.0, 47.0, 8.0), -Vec3::Y, 60.0).unwrap().point;
    // A house of bricks with a roof of planks, sunk a little into the hill.
    let foot = ground - Vec3::Y * 0.5;
    let edits = vec![
        VoxelEdit::boxed(foot, Vec3::new(5.0, 3.0, 4.0), Quat::IDENTITY, Some(VoxelMaterial::Bricks)),
        VoxelEdit::boxed(foot + Vec3::Y * 0.5, Vec3::new(4.5, 2.5, 3.5), Quat::IDENTITY, None),
        VoxelEdit::boxed(foot + Vec3::Y * 3.0, Vec3::new(5.5, 0.25, 4.5), Quat::IDENTITY, Some(VoxelMaterial::Planks)),
    ];
    let corner = foot + Vec3::new(-2.5, 2.0, -2.0);
    let mut built = volume.clone();
    built.edits = VoxelEdits::from(edits);
    // Blown out at a corner, and every round of what gave way dug out, as the game does a fifth of a second apart.
    let mut memory = voxear_render::VoxelStrainMemory::default();
    let blast = voxear_render::VoxelBlast { at: corner, radius: 1.8 };
    let (mut changes, done) = voxear_render::voxel_blast(&built, blast, &mut memory);
    let rounds = &done.settled.strain.loose;
    let loose: usize = rounds.iter().map(|round| round.dig.len()).sum();
    eprintln!("{} dug, {} rounds, {loose} voxels gave way", done.dug, rounds.len());
    assert!(loose > 1000, "{loose}");
    for c in rounds.iter().flat_map(|round| round.dig.iter()) {
        changes.set(*c, None);
    }
    let changed = changes.clone();
    {
        let volumes = scene.query::<&mut VoxelVolume>();
        let volume = volumes.into_iter().next().unwrap();
        volume.edits = built.edits.clone();
        volume.changes = Arc::new(changes);
    }
    let pixels = render(&mut renderer, &scene, 3);
    keep_image("voxels house blown in.png", &pixels);
    let low = ((foot - Vec3::new(3.5, 1.0, 3.0)) * 16.0).floor().as_ivec3();
    let made = scene.query::<&VoxelVolume>().into_iter().next().unwrap().clone();
    let reaches = |c: IVec3, ground: i32| {
        changed.get(c).is_some() || made.edits.iter().any(|edit| edit.held(c, 1.0 / 16.0, ground) != voxear_render::VoxelHeld::Not)
    };
    let (differ, kept, _) = gpu_against_cpu(&renderer, &scene, (low.to_array(), [112, 80, 96]), &reaches);
    eprintln!("{differ} differ, {kept} kept");
    assert!(kept > 1000);
    assert_eq!(differ, 0, "the GPU's voxels are the CPU's");
}
/// Tablelands with canyons cut through them, natural bridges over the
/// canyons and windows through thin walls, and spires standing out of it
/// all: the Volume parts a world of blocks' biomes and the Realm's own
/// graph lay in, which the GPU reads from what the CPU finds.
fn spired_tablelands() -> WorldGen {
    use voxear_terrain::generate::nodes::{Arches, Plateaus, Spires};
    let mut graph = Graph::default();
    let land = Plateaus { size: 300.0, low: 0.0, high: 60.0, ramps: 0.0, canyon: 50.0, ..Plateaus::default() };
    let land = graph.add(NodeKind::Plateaus(land), [0.0, 0.0]);
    let arches =
        Arches { span_from: 30.0, span_to: 90.0, often: 1.0, windows: 0.6, thickness: 5.0, ..Arches::default() };
    let arches = graph.add(NodeKind::Arches(arches), [200.0, 0.0]);
    let spires = Spires {
        size_from: 8.0,
        size_to: 20.0,
        height_from: 20.0,
        height_to: 50.0,
        spacing: 60.0,
        often: 0.6,
        ..Spires::default()
    };
    let spires = graph.add(NodeKind::Spires(spires), [400.0, 0.0]);
    let output = graph.add(NodeKind::Output(Output::default()), [600.0, 0.0]);
    assert!(graph.connect(land, 0, output, Output::HEIGHT));
    assert!(graph.connect(arches, 0, spires, Spires::GROUND) && graph.connect(spires, 0, output, Output::VOLUME));
    let world = WorldGen::new(7, 1.0, -50.0, graph);
    assert!(world.faults().is_empty(), "{:?}", world.faults());
    world
}

/// Columns over `world`'s ground where its Volume stands over it, and how
/// high: a spire's or a bridge's foot and top. Looked for every `step`
/// metres over a square `side` points a side from `from`.
fn standing_columns(world: &WorldGen, from: [f32; 2], side: usize, step: f32) -> Vec<([f32; 2], f32, [f32; 2])> {
    let volume = world.volume().expect("a Volume");
    let (xs, zs): (Vec<f32>, Vec<f32>) =
        (0..side * side).map(|i| (from[0] + (i % side) as f32 * step, from[1] + (i / side) as f32 * step)).unzip();
    let mut heights = vec![0.0; xs.len()];
    world.heights(&xs, &zs, &mut heights);
    let standing = volume.standing(&xs, &zs, &heights);
    (0..xs.len())
        .filter_map(|i| standing[i].first().map(|&span| ([xs[i], zs[i]], heights[i], span)))
        .filter(|(_, ground, [_, top])| top - ground > 4.0)
        .collect()
}

/// The voxels of the box from `low`, `size` a side, of `scene`'s endless
/// volume that the CPU has open to the air, and of those how many the GPU
/// misses, and how many it keeps where the CPU has air; with how many it
/// keeps. The GPU also keeps a row under its ground's sides, hidden, which
/// is not counted.
fn open_voxels_against_cpu(
    renderer: &Renderer,
    scene: &World,
    low: [i32; 3],
    size: [i32; 3],
) -> (usize, usize, usize, usize) {
    let volume = scene.query_ref::<&VoxelVolume>().into_iter().next().unwrap().clone();
    let (_, kept, found) = gpu_against_cpu(renderer, scene, (low, size), &|_, _| false);
    let mut solid = vec![false; found.len()];
    voxear_render::VoxelSolids::of(&volume).unwrap().fill(low, size, &mut solid);
    let at = |x: i32, y: i32, z: i32| (x + size[0] * (y + size[1] * z)) as usize;
    let (mut missing, mut extra, mut open) = (0, 0, 0);
    for z in 1..size[2] - 1 {
        for y in 1..size[1] - 1 {
            for x in 1..size[0] - 1 {
                let cpu = solid[at(x, y, z)];
                let shown = cpu
                    && [(1, 0, 0), (-1, 0, 0), (0, 1, 0), (0, -1, 0), (0, 0, 1), (0, 0, -1)]
                        .iter()
                        .any(|&(dx, dy, dz)| !solid[at(x + dx, y + dy, z + dz)]);
                let gpu = found[at(x, y, z)] != 0;
                open += usize::from(shown);
                missing += usize::from(shown && !gpu);
                if shown && !gpu && missing <= 12 && std::env::var_os("VOXEAR_MISSING").is_some() {
                    let place = [low[0] + x, low[1] + y, low[2] + z].map(|at| at as f32 / 16.0);
                    eprintln!("missing at {place:?}");
                }
                extra += usize::from(gpu && !cpu);
            }
        }
    }
    (open, missing, extra, kept)
}

#[test]
fn spires_and_natural_bridges_on_the_gpu_are_the_cpus() {
    let Some(renderer) = renderer() else { return };
    let world = spired_tablelands();
    let program = world.gpu_program().expect("it runs on the GPU");
    let volume = program.volume.as_ref().expect("its Volume runs on the GPU");
    assert_eq!(program.finds.len(), 2, "the spires and the bridges are found on the CPU: {:?}", program.finds);
    eprintln!("{} steps in {} slots; its Volume carries up {}", program.steps, program.slots, volume.carried.len());
    let standing = standing_columns(&world, [-600.0, -600.0], 160, 7.5);
    assert!(standing.len() > 40, "spires and bridges stand over {} columns", standing.len());
    standing_cells_against_cpu(&renderer, &world, &standing);
}

/// Compares the GPU's cells with the CPU's up `standing` columns of
/// `world`, from where its Volume stands over the ground to its top, and
/// a column beside each: cells a sixteenth of a metre across, nearly all
/// on the same side of the ground, and those near a surface within a
/// centimetre of it.
fn standing_cells_against_cpu(renderer: &Renderer, world: &WorldGen, standing: &[([f32; 2], f32, [f32; 2])]) {
    let size = 1.0 / 16.0;
    let mut places = Vec::new();
    for &([x, z], _, [foot, top]) in standing.iter().take(600) {
        for step in 0..40 {
            let y = foot + (top - foot) * step as f32 / 39.0 + 0.03125;
            places.push([x, y, z]);
            places.push([x + 2.3, y, z - 1.7]);
        }
    }
    let made = renderer.generated_on_gpu(world, &places, size).expect("the generator runs on the GPU");
    let cpu = world.volume().unwrap();
    let xs: Vec<f32> = places.iter().map(|p| p[0]).collect();
    let ys: Vec<f32> = places.iter().map(|p| p[1]).collect();
    let zs: Vec<f32> = places.iter().map(|p| p[2]).collect();
    let mut heights = vec![0.0; places.len()];
    world.heights(&xs, &zs, &mut heights);
    let carried = cpu.carried(&xs, &zs, &heights);
    let rows: Vec<&[f32]> = carried.rows().iter().map(Vec::as_slice).collect();
    let (mut density, mut ground) = (vec![0.0; places.len()], vec![0.0; places.len()]);
    cpu.densities(Cells { x: &xs, y: &ys, z: &zs, carried: &rows, size }, false, &mut density, &mut ground);
    let (mut sides, mut near, mut close, mut raised) = (0, 0, 0, 0);
    for (at, gpu) in made.iter().enumerate() {
        let cpu = density[at];
        sides += usize::from((gpu[4] > 0.0) == (cpu > 0.0));
        if cpu.abs() < 2.0 {
            near += 1;
            close += usize::from((gpu[4] - cpu).abs() < 0.01);
        }
        // Solid well over the ground: what the Volume stands up.
        raised += usize::from(cpu > 0.0 && ys[at] > heights[at] + 3.0);
        if (gpu[4] > 0.0) != (cpu > 0.0) && at % 97 == 0 {
            eprintln!("at {:?} over {:.2}: the GPU {:.3}, the CPU {cpu:.3}", places[at], heights[at], gpu[4]);
        }
    }
    eprintln!(
        "{} cells: {sides} on the same side, {close} of {near} near a surface within 1 cm, {raised} solid over the ground",
        places.len()
    );
    assert!(raised > places.len() / 20, "what stands over the ground to compare: {raised} cells solid over it");
    assert!(sides * 1000 >= places.len() * 998, "{sides} of {} cells on the same side", places.len());
    assert!(close * 1000 >= near * 990, "{close} of {near} near a surface within a centimetre");
}

/// Hills with islands of ground standing over them, some on stalks.
fn raised_islands() -> WorldGen {
    use voxear_terrain::generate::nodes::{Joined, Noise, RaisedLand};
    let mut graph = Graph::default();
    let hills = graph.add(NodeKind::Noise(Noise { size: 400.0, low: 0.0, high: 40.0, ..Noise::default() }), [0.0; 2]);
    let raised = RaisedLand {
        size_from: 40.0,
        size_to: 110.0,
        height_from: 30.0,
        height_to: 60.0,
        often: 0.8,
        thickness: 20.0,
        joined: Joined::Stalk,
        ..RaisedLand::default()
    };
    let raised = graph.add(NodeKind::RaisedLand(raised), [200.0, 0.0]);
    let output = graph.add(NodeKind::Output(Output::default()), [400.0, 0.0]);
    assert!(graph.connect(hills, 0, output, Output::HEIGHT) && graph.connect(raised, 0, output, Output::VOLUME));
    let world = WorldGen::new(5, 1.0, -50.0, graph);
    assert!(world.faults().is_empty(), "{:?}", world.faults());
    world
}

/// Low hills with fields of fins jutting from them, leaning and jagged.
fn fin_fields() -> WorldGen {
    use voxear_terrain::generate::nodes::{Fins, Noise};
    let mut graph = Graph::default();
    let hills = graph.add(NodeKind::Noise(Noise { size: 400.0, low: 0.0, high: 20.0, ..Noise::default() }), [0.0; 2]);
    let fins = Fins { height_from: 20.0, height_to: 50.0, spacing: 90.0, often: 0.8, jagged: 0.7, ..Fins::default() };
    let fins = graph.add(NodeKind::Fins(fins), [200.0, 0.0]);
    let output = graph.add(NodeKind::Output(Output::default()), [400.0, 0.0]);
    assert!(graph.connect(hills, 0, output, Output::HEIGHT) && graph.connect(fins, 0, output, Output::VOLUME));
    let world = WorldGen::new(6, 1.0, -50.0, graph);
    assert!(world.faults().is_empty(), "{:?}", world.faults());
    world
}

/// Rolling land cut by rifts and sinkholes, roofed over at the land's
/// height in stretches, with holes in the roof and pillars under it.
fn roofed_chasms() -> WorldGen {
    use voxear_terrain::generate::nodes::{ChasmKind, Chasms, Noise, Roof};
    let mut graph = Graph::default();
    let land = graph.add(NodeKind::Noise(Noise { size: 500.0, low: 60.0, high: 80.0, ..Noise::default() }), [0.0; 2]);
    let chasms = Chasms {
        shape: ChasmKind::Both,
        size: 500.0,
        often: 0.7,
        width_from: 40.0,
        width_to: 110.0,
        depth_from: 30.0,
        depth_to: 50.0,
        ledges: 6.0,
        ..Chasms::default()
    };
    let chasms = graph.add(NodeKind::Chasms(chasms), [200.0, 0.0]);
    let roof =
        Roof { thickness: 10.0, cover: 0.8, openings: 0.25, opening_size: 25.0, pillars: 0.6, ..Roof::default() };
    let roof = graph.add(NodeKind::Roof(roof), [400.0, 0.0]);
    let output = graph.add(NodeKind::Output(Output::default()), [600.0, 0.0]);
    assert!(graph.connect(land, 0, chasms, Chasms::GROUND));
    assert!(graph.connect(chasms, Chasms::HEIGHT, output, Output::HEIGHT));
    assert!(graph.connect(chasms, Chasms::RIM, roof, Roof::TOP));
    assert!(graph.connect(roof, 0, output, Output::VOLUME));
    let world = WorldGen::new(8, 1.0, -50.0, graph);
    assert!(world.faults().is_empty(), "{:?}", world.faults());
    world
}

#[test]
fn raised_land_fins_and_roofs_on_the_gpu_are_the_cpus() {
    let Some(renderer) = renderer() else { return };
    for (name, world, finds) in
        [("raised land", raised_islands(), 1), ("fins", fin_fields(), 1), ("roofs", roofed_chasms(), 0)]
    {
        let program = world.gpu_program().unwrap_or_else(|names| panic!("{name} run on the GPU: {names:?}"));
        let volume = program.volume.as_ref().unwrap_or_else(|| panic!("{name}' Volume runs on the GPU"));
        assert!(program.left_out.is_empty(), "{name} leave out {:?}", program.left_out);
        assert_eq!(program.finds.len(), finds, "{name}: what is found on the CPU: {:?}", program.finds);
        eprintln!(
            "{name}: {} steps in {} slots; its Volume carries up {} with {} spans",
            program.steps,
            program.slots,
            volume.carried.len(),
            volume.spans.len()
        );
        let standing = standing_columns(&world, [-600.0, -600.0], 160, 7.5);
        assert!(standing.len() > 40, "{name} stand over {} columns", standing.len());
        standing_cells_against_cpu(&renderer, &world, &standing);
    }
}

/// Draws `world` in an endless volume beside the column where its Volume
/// stands highest over its ground, near `from`, keeps the picture as
/// `name`, and checks that every voxel the CPU has open to the air at
/// heights through it the GPU keeps, and none in its air; and that the
/// CPU's ray from over the column meets it over the ground.
fn endless_volume_stands_as_the_cpu_finds(world: WorldGen, from: [f32; 2], name: &str) {
    let Some(mut renderer) = renderer() else { return };
    let world = Arc::new(world);
    let standing = standing_columns(&world, from, 120, 5.0);
    let (column, ground, [foot, top]) =
        standing.iter().copied().max_by(|a, b| (a.2[1] - a.1).total_cmp(&(b.2[1] - b.1))).expect("a column");
    eprintln!("{name}: at {column:?} over {ground:.1}, from {foot:.1} to {top:.1}");
    let low = world.height_at(column[0] - 40.0, column[1] - 40.0).min(ground).min(foot) - 20.0;
    let mut scene = generated_view(world.clone(), column[0] - 40.0, column[1] - 40.0, 0.0, 5.0);
    for volume in scene.query::<&mut VoxelVolume>() {
        volume.size.y = 160.0;
        volume.reach = 96.0;
        volume.ground = Some(VoxelGround { grass: 0.0, flowers: 0.0, ..VoxelGround::default() });
        volume.generator.as_mut().unwrap().floor = low;
    }
    {
        let camera = scene.query::<(&Camera, &mut Transform)>().into_iter().next().unwrap().1;
        camera.position.y = ground - low + 12.0;
        camera.rotation = Quat::from_rotation_y(-135f32.to_radians()) * Quat::from_rotation_x(-10f32.to_radians());
    }
    let pixels = render(&mut renderer, &scene, 3);
    keep_image(&format!("{name}.png"), &pixels);
    let per = 16;
    let (mut all_open, mut all_missing, mut all_extra) = (0, 0, 0);
    for up in [0.1f32, 0.5, 0.9] {
        let y = ((foot.max(ground - 2.0) + (top - foot.max(ground - 2.0)) * up - low) * per as f32) as i32;
        let corner = [(column[0] * per as f32) as i32 - 200, y - 20, (column[1] * per as f32) as i32 - 200];
        let (open, missing, extra, kept) = open_voxels_against_cpu(&renderer, &scene, corner, [400, 40, 400]);
        eprintln!("{name} {:.0}% up: {kept} kept, {open} open on the CPU, {missing} missing, {extra} over", up * 100.0);
        (all_open, all_missing, all_extra) = (all_open + open, all_missing + missing, all_extra + extra);
    }
    eprintln!("{name}: {all_open} open, {all_missing} missing, {all_extra} over");
    assert!(all_open > 1000, "{name}: {all_open} voxels open to the air to compare");
    // A voxel column at an edge may go either way where what places the edge is steep: a roof's edge is where the land
    // under it is low enough, which on a chasm's wall falls 28 m a metre, so the last bits of the noise the GPU reads
    // differently from the CPU move it by a column.
    assert!(
        all_missing * 200 <= all_open && all_extra * 200 <= all_open,
        "{name}: the GPU's is the CPU's: {all_missing} missing, {all_extra} over, of {all_open}"
    );
    let volume = scene.query_ref::<&VoxelVolume>().into_iter().next().unwrap().clone();
    let over = Vec3::new(column[0], 159.0, column[1]);
    let hit = voxear_render::voxel_raycast(&volume, Vec3::ZERO, over, -Vec3::Y, 160.0).expect("what stands there");
    assert!(hit.point.y > ground - low + 3.0, "{name}: the ray meets it at {:.1}, over its ground", hit.point.y);
}

/// Tablelands cut by chasms, with every part a Volume stands up over the
/// ground: natural bridges, spires, islands, fins and roofs over the
/// chasms, one on another, carrying up more than a dozen numbers.
fn every_standing_part() -> WorldGen {
    use voxear_terrain::generate::nodes::{
        Arches, ChasmKind, Chasms, Fins, Joined, Plateaus, RaisedLand, Roof, Spires,
    };
    let mut graph = Graph::default();
    let land = Plateaus { size: 300.0, low: 0.0, high: 40.0, ramps: 0.0, canyon: 40.0, ..Plateaus::default() };
    let land = graph.add(NodeKind::Plateaus(land), [0.0, 0.0]);
    let chasms = Chasms {
        shape: ChasmKind::Sinkholes,
        often: 0.5,
        width_from: 40.0,
        width_to: 90.0,
        depth_from: 20.0,
        depth_to: 40.0,
        ..Chasms::default()
    };
    let chasms = graph.add(NodeKind::Chasms(chasms), [200.0, 0.0]);
    let arches = graph.add(NodeKind::Arches(Arches { often: 0.8, ..Arches::default() }), [0.0, 200.0]);
    let spires = Spires { size_from: 8.0, size_to: 16.0, height_from: 20.0, height_to: 40.0, ..Spires::default() };
    let spires = graph.add(NodeKind::Spires(spires), [200.0, 200.0]);
    let raised = RaisedLand {
        size_from: 40.0,
        size_to: 90.0,
        height_from: 40.0,
        height_to: 60.0,
        thickness: 15.0,
        joined: Joined::Floating,
        ..RaisedLand::default()
    };
    let raised = graph.add(NodeKind::RaisedLand(raised), [400.0, 200.0]);
    let fins = Fins { height_from: 15.0, height_to: 35.0, spacing: 110.0, often: 0.6, ..Fins::default() };
    let fins = graph.add(NodeKind::Fins(fins), [600.0, 200.0]);
    let roof = graph.add(NodeKind::Roof(Roof { thickness: 8.0, cover: 0.8, ..Roof::default() }), [800.0, 200.0]);
    let output = graph.add(NodeKind::Output(Output::default()), [1000.0, 0.0]);
    assert!(graph.connect(land, 0, chasms, Chasms::GROUND));
    assert!(graph.connect(chasms, Chasms::HEIGHT, output, Output::HEIGHT));
    assert!(graph.connect(arches, 0, spires, Spires::GROUND) && graph.connect(spires, 0, raised, RaisedLand::GROUND));
    assert!(graph.connect(raised, 0, fins, Fins::GROUND) && graph.connect(fins, 0, roof, Roof::GROUND));
    assert!(graph.connect(chasms, Chasms::RIM, roof, Roof::TOP) && graph.connect(roof, 0, output, Output::VOLUME));
    let world = WorldGen::new(9, 1.0, -50.0, graph);
    assert!(world.faults().is_empty(), "{:?}", world.faults());
    world
}

#[test]
fn an_endless_volume_draws_every_standing_part_at_once_as_the_cpu_finds_them() {
    let world = every_standing_part();
    let program = world.gpu_program().expect("it runs on the GPU");
    let volume = program.volume.as_ref().expect("its Volume runs on the GPU");
    eprintln!("its Volume carries up {} with {} spans", volume.carried.len(), volume.spans.len());
    assert!(volume.carried.len() > 12 && volume.spans.len() > 4, "more than a Volume once carried");
    assert_eq!(program.finds.len(), 4, "the bridges, spires, islands and fins are found on the CPU");
    endless_volume_stands_as_the_cpu_finds(world, [-300.0, -300.0], "every standing part");
}

#[test]
fn an_endless_volume_draws_raised_land_as_the_cpu_finds_it() {
    endless_volume_stands_as_the_cpu_finds(raised_islands(), [-300.0, -300.0], "raised land");
}

#[test]
fn an_endless_volume_draws_fins_as_the_cpu_finds_them() {
    endless_volume_stands_as_the_cpu_finds(fin_fields(), [-300.0, -300.0], "fins");
}

#[test]
fn an_endless_volume_draws_a_roof_over_chasms_as_the_cpu_finds_it() {
    endless_volume_stands_as_the_cpu_finds(roofed_chasms(), [-300.0, -300.0], "roof over chasms");
}

#[test]
fn an_endless_volume_draws_its_generators_spires_and_bridges_as_the_cpu_finds_them() {
    let Some(mut renderer) = renderer() else { return };
    let world = Arc::new(spired_tablelands());
    // The spire standing tallest over its ground near the middle, and a bridge: solid over open air.
    let standing = standing_columns(&world, [-300.0, -300.0], 120, 5.0);
    let (spire, spire_ground, [_, spire_top]) =
        standing.iter().copied().max_by(|a, b| (a.2[1] - a.1).total_cmp(&(b.2[1] - b.1))).expect("a spire");
    eprintln!("a spire at {spire:?} from {spire_ground:.1} to {spire_top:.1}");
    let low = world.height_at(spire[0] - 40.0, spire[1] - 40.0).min(spire_ground) - 30.0;
    let mut scene = generated_view(world.clone(), spire[0] - 40.0, spire[1] - 40.0, 0.0, 5.0);
    for volume in scene.query::<&mut VoxelVolume>() {
        volume.size.y = 160.0;
        volume.reach = 96.0;
        volume.ground = Some(VoxelGround { grass: 0.0, flowers: 0.0, ..VoxelGround::default() });
        volume.generator.as_mut().unwrap().floor = low;
    }
    {
        let camera = scene.query::<(&Camera, &mut Transform)>().into_iter().next().unwrap().1;
        camera.position.y = spire_ground - low + 12.0;
        camera.rotation = Quat::from_rotation_y(-135f32.to_radians()) * Quat::from_rotation_x(-15f32.to_radians());
    }
    let pixels = render(&mut renderer, &scene, 3);
    keep_image("spires and bridges.png", &pixels);
    // Up the spire, every voxel the CPU has open to the air the GPU keeps, and the GPU keeps none in its air.
    let per = 16;
    let volume = scene.query_ref::<&VoxelVolume>().into_iter().next().unwrap().clone();
    for up in [0.3f32, 0.6, 0.85] {
        let y = ((spire_ground + (spire_top - spire_ground) * up - low) * per as f32) as i32;
        let low_corner = [(spire[0] * per as f32) as i32 - 200, y - 20, (spire[1] * per as f32) as i32 - 200];
        let (open, missing, extra, kept) = open_voxels_against_cpu(&renderer, &scene, low_corner, [400, 40, 400]);
        eprintln!(
            "{:.0}% up the spire: {kept} kept, {open} open on the CPU, {missing} missing, {extra} over",
            up * 100.0
        );
        assert!(open > 300, "the CPU's spire {:.0}% up: {open} voxels open to the air", up * 100.0);
        assert!(
            missing * 200 < open && extra * 200 < open,
            "the GPU's spire {:.0}% up is the CPU's: {missing} missing, {extra} over",
            up * 100.0
        );
    }
    // The CPU's ray from over the spire meets its top where the GPU draws it.
    let over = Vec3::new(spire[0], 159.0, spire[1]);
    let hit = voxear_render::voxel_raycast(&volume, Vec3::ZERO, over, -Vec3::Y, 160.0).expect("the spire");
    assert!(hit.point.y > spire_ground - low + 4.0, "the ray meets the spire at {:.1}, over its ground", hit.point.y);
}

#[test]
fn a_biomes_rock_layers_are_laid_in_voxels_as_a_world_of_blocks_lays_them() {
    use voxear_terrain::generate::{BiomeBlocks, BiomeDef, Biomes, RockLayer, RockLayers, Strata, WorldBiomes};
    let Some(mut renderer) = renderer() else { return };
    let world = Arc::new(without_rivers(&starter("Rolling Hills")));
    // One biome everywhere, all of its ground steep, so its rock layers show from the top down: red, green and blue
    // bands, leaning and wandering.
    let layer = |name: &str, thickness: f32| RockLayer { block: Some(name.to_owned()), thickness };
    let layers = RockLayers {
        tilt: 3.0,
        wander: 4.0,
        layers: vec![layer("red", 1.5), layer("green", 0.75), layer("blue", 2.0)],
    };
    let number = |name: &str| match name {
        "red" => 5,
        "green" => 6,
        "blue" => 7,
        _ => 0,
    };
    let strata = Arc::new(Strata::of(&layers, number).expect("layers"));
    let blocks = BiomeBlocks {
        top: 1,
        under: 2,
        deep: 3,
        steep: 4,
        steep_slope: 0.0,
        strata: Some(strata.clone()),
        ..BiomeBlocks::default()
    };
    let any = BiomeDef { temperature: [-50.0, 60.0], humidity: [0.0, 1.0], ..BiomeDef::default() };
    let biomes =
        WorldBiomes { biomes: Biomes::new(vec![any], 0.0, 0.4, 7), blocks: vec![blocks], regions: None, painted: None };
    let gpu = biomes.gpu([1, 2, 3], 3, 1.0);
    let colour_of = |block: u16| match block {
        5 => [200u8, 40, 40],
        6 => [40, 200, 40],
        7 => [40, 40, 200],
        _ => [128, 128, 128],
    };
    let voxel_biomes =
        VoxelBiomes { colours: gpu.blocks.iter().map(|&block| colour_of(block)).collect(), words: gpu.words };
    let mut scene = generated_view(world.clone(), 8.0, 8.0, 10.0, 40.0);
    for volume in scene.query::<&mut VoxelVolume>() {
        volume.ground = Some(VoxelGround { grass: 0.0, flowers: 0.0, ..VoxelGround::default() });
        volume.generator.as_mut().unwrap().biomes = Some(Arc::new(voxel_biomes.clone()));
    }
    let pixels = render(&mut renderer, &scene, 3);
    keep_image("rock layers.png", &pixels);
    let (entity, volume) = scene
        .query_ref::<(voxear_ecs::Entity, &VoxelVolume)>()
        .into_iter()
        .map(|(entity, volume)| (entity, volume.clone()))
        .next()
        .unwrap();
    let generator = volume.generator.clone().unwrap();
    // Each column's top voxel, and the band the CPU's layers put at its height.
    let per = 16.0;
    let solids = voxear_render::VoxelSolids::of(&volume).unwrap();
    let columns: Vec<[i32; 2]> = (0..400).map(|i| [(i % 20) * 37 - 300, (i / 20) * 41 - 300]).collect();
    let mut cells = Vec::new();
    for &[x, z] in &columns {
        let h = solids.heights([x, z], [1, 1])[0];
        cells.push([x, h, z]);
    }
    let (found, palette) = renderer.voxels_on_gpu(entity, &cells).unwrap().expect("an endless volume");
    let (mut same, mut kept) = (0, 0);
    let bands = [(5u16, [200, 40, 40]), (6, [40, 200, 40]), (7, [40, 40, 200])];
    for (at, cell) in cells.iter().enumerate() {
        if found[at] == 0 {
            continue;
        }
        kept += 1;
        let c = palette[(found[at] - 1) as usize];
        // The band whose colour, or its darker shade, is nearest.
        let near = |colour: [i32; 3]| (0..3).map(|i| (i32::from(c[i]) - colour[i]).abs()).sum::<i32>();
        let shade =
            |colour: [i32; 3], dark: bool| if dark { colour.map(|v| (v as f32 * 0.86).round() as i32) } else { colour };
        let gpu = bands
            .iter()
            .min_by_key(|(_, colour)| near(shade(*colour, false)).min(near(shade(*colour, true))))
            .unwrap()
            .0;
        let gx = (cell[0] as f32 + 0.5) / per + generator.at[0];
        let gz = (cell[2] as f32 + 0.5) / per + generator.at[1];
        let height = (cell[1] as f32 + 0.5) / per + generator.floor;
        let cpu = strata.block(height - strata.lift(gx, gz));
        same += usize::from(gpu == cpu);
    }
    eprintln!("{same} of {kept} top voxels in the CPU's band, of {} columns", cells.len());
    assert!(kept > 300, "the columns' top voxels are kept: {kept}");
    assert!(same * 100 >= kept * 97, "{same} of {kept} in the CPU's band");
}

#[test]
fn caves_in_a_volume_hundreds_of_metres_tall_are_made_as_in_a_short_one() {
    let Some(mut renderer) = renderer() else { return };
    let world = Arc::new(caved_alpine());
    let ground = world.height_at(300.0, 300.0);
    let mut scene = generated_view(world.clone(), 300.0, 300.0, 20.0, 30.0);
    for volume in scene.query::<&mut VoxelVolume>() {
        volume.size.y = 720.0;
        volume.reach = 96.0;
        volume.ground = Some(VoxelGround { grass: 0.0, flowers: 0.0, ..VoxelGround::default() });
        volume.generator.as_mut().unwrap().floor = ground - 400.0;
    }
    {
        let camera = scene.query::<(&Camera, &mut Transform)>().into_iter().next().unwrap().1;
        camera.position.y = 420.0;
    }
    let pixels = render(&mut renderer, &scene, 10);
    keep_image("tall caves.png", &pixels);
    // The voxels open to the air round the ground under the camera, overhangs and caves' mouths, are the CPU's.
    let top = ((ground - (ground - 400.0)) * 16.0) as i32;
    let low = [300 * 16 - 64, top - 96, 300 * 16 - 64];
    let (open, missing, extra, kept) = open_voxels_against_cpu(&renderer, &scene, low, [128, 160, 128]);
    eprintln!("{kept} kept, {open} open on the CPU, {missing} missing, {extra} over");
    assert!(open > 10_000, "the CPU's ground: {open} voxels open to the air");
    assert!(
        missing * 100 < open && extra * 100 < open,
        "the GPU's ground is the CPU's: {missing} missing, {extra} over"
    );
}

#[test]
fn an_endless_volume_is_made_round_the_camera_looked_through() {
    let Some(mut renderer) = renderer() else { return };
    let world = Arc::new(without_rivers(&starter("Rolling Hills")));
    let mut scene = bare_hills_view();
    // A second camera 600 m off, which the view looks through: the volume's ground is made under it, not under the
    // first camera.
    let ground = world.height_at(608.0, 8.0);
    let floor = scene.query_ref::<&VoxelVolume>().into_iter().next().unwrap().generator.as_ref().unwrap().floor;
    let look = Quat::from_rotation_x(60f32.to_radians());
    let far =
        scene.spawn((Camera::default(), Transform::new(Vec3::new(608.0, ground - floor + 10.0, 8.0), look, Vec3::ONE)));
    renderer
        .set_view_options(voxear_render::ViewOptions { camera: Some(far), ..voxear_render::ViewOptions::default() });
    render(&mut renderer, &scene, 3);
    let (entity, _) = scene.query_ref::<(voxear_ecs::Entity, &VoxelVolume)>().into_iter().next().unwrap();
    let top = ((ground - floor) * 16.0) as i32;
    let cells: Vec<[i32; 3]> =
        (0..64).flat_map(|i| (-8..8).map(move |y| [608 * 16 + i * 3 - 96, top + y, 8 * 16])).collect();
    let (found, _) = renderer.voxels_on_gpu(entity, &cells).unwrap().expect("an endless volume");
    let kept = found.iter().filter(|&&place| place != 0).count();
    assert!(kept > 50, "the ground under the camera looked through is made: {kept} voxels kept");
}

#[test]
fn a_turning_volume_is_drawn_as_sharp_as_one_held_still_with_the_anti_aliasing_on() {
    let Some(mut renderer) = renderer() else { return };
    // The field spun about its middle, 3 degrees a frame, seen from above through the anti-aliasing: its voxels'
    // motion is the volume's own, so its pillar and edges are drawn where they are, not smeared along where they were.
    let mut world = field(false);
    world.insert_resource(PostProcess::neutral());
    let pose = |world: &mut World, degrees: f32| {
        let turn = Quat::from_rotation_y(degrees.to_radians());
        for (_, place) in world.query::<(&VoxelVolume, &mut Transform)>() {
            place.rotation = turn;
            place.position = Vec3::new(8.0, 0.0, 8.0) - turn * Vec3::new(8.0, 0.0, 8.0);
        }
    };
    let last = 120.0;
    pose(&mut world, last);
    let still = render(&mut renderer, &world, 40);
    keep_image("voxel field held still.png", &still);
    let mut time = 10.0;
    for frame in 0..40 {
        pose(&mut world, last - 3.0 * (39 - frame) as f32);
        time += 1.0 / 60.0;
        renderer.render(&world, time).expect("frame renders");
    }
    let turning = renderer.read_pixels().expect("pixels").2;
    keep_image("voxel field turning.png", &turning);
    // Its edges and the grass's grain differ from the sky and the ground beside by a little: smeared, they are 3,138
    // pixels apart by more than 12, with the camera's motion alone.
    let (mut apart, mut all) = (0, 0);
    for y in 0..HEIGHT {
        for x in 0..WIDTH {
            let (a, b) = (rgb_at(&still, x, y), rgb_at(&turning, x, y));
            apart += usize::from((0..3).any(|i| (a[i] - b[i]).abs() > 12));
            all += 1;
        }
    }
    eprintln!("{apart} of {all} pixels apart turning from held still");
    assert!(apart < 1500, "{apart} of {all} pixels apart");
}

#[test]
fn pieces_stamped_turned_are_drawn_whole_and_one_nearly_square_square() {
    use voxear_core::math::{IVec3, Mat4};
    let Some(mut renderer) = renderer() else { return };
    // Flat bare ground, nothing between the camera and the pieces.
    let mut scene = bare_hills_view();
    for volume in scene.query::<&mut VoxelVolume>() {
        volume.generator = None;
        volume.ground = Some(VoxelGround { height: 24.0, hills: 0.0, grass: 0.0, flowers: 0.0, ..VoxelGround::default() });
    }
    let volume = scene.query::<&VoxelVolume>().into_iter().next().unwrap().clone();
    let ground = voxear_render::voxel_raycast(&volume, Vec3::ZERO, Vec3::new(8.0, 47.0, 8.0), -Vec3::Y, 60.0).unwrap().point;
    let block = |size: [u32; 3], colour: [u8; 4]| {
        let mut voxels = Vec::new();
        for z in 0..size[2] {
            for y in 0..size[1] {
                for x in 0..size[0] {
                    // A darker stripe every fourth voxel along X, to see its rows by.
                    voxels.push(([x as u16, y as u16, z as u16], if x % 4 == 0 { 2u8 } else { 1u8 }));
                }
            }
        }
        let dark = [colour[0] / 2, colour[1] / 2, colour[2] / 2, 255];
        voxear_render::VoxelPiece {
            low: IVec3::ZERO,
            size,
            voxels,
            palette: vec![colour, dark],
            wood: vec![true, true],
            voxel: 1.0 / 16.0,
            mass: 1.0,
        }
    };
    // In the air over the ground: a block 4 degrees off square, the same turned well off square, and a plank a
    // voxel thick turned.
    let up = ground + Vec3::Y * 1.5;
    let pieces = [
        (block([24, 8, 16], [190, 150, 110, 255]), Mat4::from_translation(up + Vec3::new(-3.2, 0.0, -0.5)) * Mat4::from_rotation_y(4f32.to_radians())),
        (
            block([24, 8, 16], [170, 170, 180, 255]),
            Mat4::from_translation(up + Vec3::new(-0.6, 0.0, -0.5)) * Mat4::from_rotation_z(30f32.to_radians()) * Mat4::from_rotation_y(20f32.to_radians()),
        ),
        (
            block([40, 1, 10], [150, 110, 70, 255]),
            Mat4::from_translation(up + Vec3::new(1.8, 0.0, -0.3)) * Mat4::from_rotation_z(35f32.to_radians()) * Mat4::from_rotation_x(15f32.to_radians()),
        ),
    ];
    let mut changes = voxear_render::VoxelChanges::default();
    for (piece, pose) in &pieces {
        let placed = voxear_render::voxel_stamp(&volume, &mut changes, piece, *pose);
        assert!(placed as f32 > piece.voxels.len() as f32 * 0.95, "{placed} of {}", piece.voxels.len());
    }
    let changed = changes.clone();
    for volume in scene.query::<&mut VoxelVolume>() {
        volume.changes = Arc::new(changes.clone());
    }
    // Looked at from in front, a little over them: the camera faces +Z, tipped down.
    for (_, place) in scene.query::<(&Camera, &mut Transform)>() {
        let (eye, at) = (Vec3::new(7.6, ground.y + 2.3, 4.6), Vec3::new(7.6, ground.y + 1.8, 8.0));
        let down = ((eye.y - at.y) / (at.z - eye.z)).atan();
        place.position = eye;
        place.rotation = Quat::from_rotation_x(down);
    }
    let pixels = render(&mut renderer, &scene, 3);
    keep_image("voxels pieces stamped turned.png", &pixels);
    let low = ((ground + Vec3::new(-4.5, 0.5, -2.0)) * 16.0).floor().as_ivec3();
    let reaches = |c: IVec3, _: i32| changed.get(c).is_some();
    let (differ, kept, _) = gpu_against_cpu(&renderer, &scene, (low.to_array(), [144, 64, 64]), &reaches);
    eprintln!("{differ} differ, {kept} kept");
    assert!(kept > 500);
    assert_eq!(differ, 0, "the GPU's voxels are the CPU's");
}

/// Where on screen a point is, seen straight down from `height` metres over
/// `(cx, ·, cz)` with `generated_view`'s camera: +x to the right, +z up.
fn under_camera(height: f32, cx: f32, cz: f32, x: f32, z: f32) -> (u32, u32) {
    let half = (30f32).to_radians().tan() * height;
    let u = (x - cx) / (half * WIDTH as f32 / HEIGHT as f32);
    let v = (z - cz) / half;
    (((u + 1.0) * 0.5 * WIDTH as f32) as u32, ((1.0 - v) * 0.5 * HEIGHT as f32) as u32)
}

/// How many of the pixels in a square `side` across round `at` are water's
/// green-blue.
fn watery_round(pixels: &[u8], at: (u32, u32), side: u32) -> usize {
    let mut watery = 0;
    for dy in 0..side {
        for dx in 0..side {
            let [r, g, b] = rgb_at(pixels, at.0 + dx - side / 2, at.1 + dy - side / 2);
            watery += usize::from(b > r + 8 && g > r + 8);
        }
    }
    watery
}

/// A place beside a river on Rolling Hills: the river's water, a dry bank
/// a little way along +X from it, and a dry place further on for a pond,
/// all in the volume's metres (`generated_view`'s volume has its corner at
/// the world's middle).
struct RiverBank {
    world: Arc<WorldGen>,
    river: [f32; 2],
    edge: f32,
    pond: [f32; 2],
}

fn river_bank() -> RiverBank {
    let world = Arc::new(starter("Rolling Hills"));
    let ([x, z], _, _) = river_in(&world, 0.8);
    let volume = generated_view(world.clone(), x, z, 8.0, 90.0).query_ref::<&VoxelVolume>().into_iter().next().unwrap().clone();
    let wet = |x: f32| voxear_render::voxel_water_at(&volume, Vec3::ZERO, Vec3::new(x, 30.0, z)).is_some();
    let edge = (0..200).map(|i| x + i as f32 * 0.25).find(|&x| !wet(x) && !wet(x + 0.5)).expect("a bank");
    let pond = (0..200)
        .map(|i| edge + 8.0 + i as f32 * 0.5)
        .find(|&x| (0..12).all(|k| !wet(x - 3.0 + k as f32 * 0.5)))
        .expect("dry ground for a pond");
    RiverBank { world, river: [x, z], edge, pond: [pond, z] }
}

#[test]
fn water_poured_into_a_pit_and_a_trench_dug_from_a_river_are_drawn_and_read_as_the_rivers_water() {
    let Some(mut renderer) = renderer() else { return };
    let bank = river_bank();
    let [px, pz] = bank.pond;
    let mut scene = generated_view(bank.world.clone(), px, pz, 6.0, 90.0);
    let pond_ground = {
        let volume = scene.query_ref::<&VoxelVolume>().into_iter().next().unwrap();
        voxear_render::voxel_ground_at(volume, px, pz).expect("ground").0
    };
    // The camera 6 m over the pond's ground.
    for (_, transform) in scene.query::<(&Camera, &mut Transform)>() {
        transform.position.y = pond_ground + 6.0;
    }
    // A pit 2.5 m across and a metre deep, dug and drawn dry.
    let pit = VoxelEdit::boxed(Vec3::new(px, pond_ground - 1.0, pz), Vec3::new(2.5, 1.0, 2.5), Quat::IDENTITY, None);
    for volume in scene.query::<&mut VoxelVolume>() {
        volume.edits.push(pit.clone());
        voxear_render::voxel_water_after_edit(volume, &pit);
    }
    let dry = render(&mut renderer, &scene, 3);
    keep_image("pond dug.png", &dry);
    // Water poured from over its middle fills it to its rim, its lowest side, and no higher.
    let started = std::time::Instant::now();
    let poured = {
        let volume = scene.query::<&mut VoxelVolume>().into_iter().next().unwrap();
        let cell = (Vec3::new(px, pond_ground + 0.5, pz) * 16.0).floor().as_ivec3();
        voxear_render::voxel_pour(volume, &[cell], None)
    };
    eprintln!("pond poured in {:?}: {poured:?}", started.elapsed());
    let level = poured.level.expect("water stands in the pit");
    assert!(poured.voxels > 2 * 16 * 16 * 16, "{poured:?}");
    assert!(level <= pond_ground + 0.5 && level > pond_ground - 1.0, "{level} against the ground at {pond_ground}");
    let wet = render(&mut renderer, &scene, 3);
    keep_image("pond poured.png", &wet);
    let middle = under_camera(6.0 - (pond_ground - level).max(0.0), px, pz, px, pz);
    let (before, after) = (watery_round(&dry, middle, 30), watery_round(&wet, middle, 30));
    assert!(before < 100 && after > 700, "water in the pit: {before} pixels before, {after} after, of 900");
    // Read as water: things float on it, and rays and collision pass through it to the bed.
    let volume = scene.query_ref::<&VoxelVolume>().into_iter().next().unwrap().clone();
    let water = voxear_render::voxel_water_at(&volume, Vec3::ZERO, Vec3::new(px, level - 0.3, pz)).expect("water");
    assert!((water.height - level).abs() < 1e-3, "{} against {level}", water.height);
    let hit = voxear_render::voxel_raycast(&volume, Vec3::ZERO, Vec3::new(px, level + 2.0, pz), -Vec3::Y, 10.0).unwrap();
    assert!(hit.point.y < level - 0.5, "the ray meets the bed at {}, under the water at {level}", hit.point.y);
    // Drawn smooth, it is squares of smooth water over the pit.
    for volume in scene.query::<&mut VoxelVolume>() {
        volume.water = voxear_render::VoxelWaterLook::Smooth;
    }
    let smooth = render(&mut renderer, &scene, 3);
    keep_image("pond poured smooth.png", &smooth);
    assert!(renderer.stats().voxels.water_squares > 0);
    let smooth_watery = watery_round(&smooth, middle, 30);
    assert!(smooth_watery > 700, "smooth water in the pit: {smooth_watery} of 900");

    // A trench dug from the river into its bank, below the river's level, fills from it.
    let [rx, rz] = bank.river;
    let mut scene = generated_view(bank.world.clone(), bank.edge + 1.0, rz, 6.0, 90.0);
    let (river_level, bank_ground) = {
        let volume = scene.query_ref::<&VoxelVolume>().into_iter().next().unwrap();
        let river = voxear_render::voxel_water_at(volume, Vec3::ZERO, Vec3::new(rx, 30.0, rz)).unwrap().height;
        (river, voxear_render::voxel_ground_at(volume, bank.edge + 1.5, rz).expect("ground").0)
    };
    for (_, transform) in scene.query::<(&Camera, &mut Transform)>() {
        transform.position.y = bank_ground + 6.0;
    }
    let trench = VoxelEdit::boxed(
        Vec3::new(bank.edge + 1.0, river_level - 0.75, rz),
        Vec3::new(3.0, bank_ground - river_level + 2.0, 1.5),
        Quat::IDENTITY,
        None,
    );
    let undug = render(&mut renderer, &scene, 3);
    keep_image("trench before.png", &undug);
    let started = std::time::Instant::now();
    let filled = {
        let volume = scene.query::<&mut VoxelVolume>().into_iter().next().unwrap();
        volume.edits.push(trench.clone());
        voxear_render::voxel_water_after_edit(volume, &trench)
    };
    eprintln!("trench dug and filled in {:?}: {filled:?}", started.elapsed());
    assert!(filled.voxels > 2 * 16 * 16 * 8, "{filled:?}");
    let filled_level = filled.level.unwrap();
    assert!((filled_level - river_level).abs() < 0.2, "filled to {filled_level} beside the river at {river_level}");
    let dug = render(&mut renderer, &scene, 3);
    keep_image("trench dug.png", &dug);
    let middle = under_camera(6.0 - (bank_ground - filled_level), bank.edge + 1.0, rz, bank.edge + 1.5, rz);
    let (before, after) = (watery_round(&undug, middle, 20), watery_round(&dug, middle, 20));
    assert!(before < 100 && after > 300, "water in the trench: {before} pixels before, {after} after, of 400");
}

/// What water placed costs at 1920×1080: the frame and the voxel passes,
/// the least of 60 frames each, over a pit dug on Rolling Hills, dry and
/// with water poured into it, as voxels and smooth.
/// Run by hand: `cargo test -p voxear_render --test voxels measure_water_placed -- --ignored --nocapture`.
#[test]
#[ignore]
fn measure_water_placed() {
    let Ok(mut renderer) = Renderer::new_offscreen(1920, 1080, &RendererSettings::default()) else { return };
    let bank = river_bank();
    let [px, pz] = bank.pond;
    let mut scene = generated_view(bank.world.clone(), px, pz, 6.0, 90.0);
    let ground = voxear_render::voxel_ground_at(scene.query_ref::<&VoxelVolume>().into_iter().next().unwrap(), px, pz).unwrap().0;
    for (_, transform) in scene.query::<(&Camera, &mut Transform)>() {
        transform.position.y = ground + 6.0;
    }
    let pit = VoxelEdit::boxed(Vec3::new(px, ground - 1.0, pz), Vec3::new(5.0, 1.0, 5.0), Quat::IDENTITY, None);
    let least = |renderer: &mut Renderer, scene: &World, name: &str| {
        render(renderer, scene, 3);
        let mut frame = f32::MAX;
        let mut passes: std::collections::BTreeMap<String, f32> = Default::default();
        for i in 0..60 {
            renderer.render(scene, 1.0 + i as f32 / 60.0).unwrap();
            frame = frame.min(renderer.gpu_frame_ms());
            for (pass, ms) in renderer.timings() {
                if pass.contains("oxel") || pass.contains("ater") {
                    let kept = passes.entry(pass.clone()).or_insert(f32::MAX);
                    *kept = kept.min(*ms);
                }
            }
        }
        eprintln!("{name}: frame {frame:.2} ms, {passes:?}");
    };
    for volume in scene.query::<&mut VoxelVolume>() {
        volume.edits.push(pit.clone());
    }
    least(&mut renderer, &scene, "pit, dry");
    for volume in scene.query::<&mut VoxelVolume>() {
        let started = std::time::Instant::now();
        let poured = voxear_render::voxel_pour(volume, &[(Vec3::new(px, ground, pz) * 16.0).floor().as_ivec3()], None);
        eprintln!("poured in {:?}: {poured:?}", started.elapsed());
        let started = std::time::Instant::now();
        let away = voxear_render::voxel_pour(volume, &[(Vec3::new(px + 8.0, ground + 1.0, pz) * 16.0).floor().as_ivec3()], None);
        eprintln!("poured on open ground in {:?}: {away:?}", started.elapsed());
    }
    least(&mut renderer, &scene, "pond, voxels");
    for volume in scene.query::<&mut VoxelVolume>() {
        volume.water = voxear_render::VoxelWaterLook::Smooth;
    }
    least(&mut renderer, &scene, "pond, smooth");
}

#[test]
fn voxel_ground_is_matte_unless_given_a_finish_and_then_shines_towards_the_sun() {
    let Some(mut renderer) = renderer() else { return };
    // The flat field seen low across it, a metre over it, from the sun's side and from the other: matte ground is as
    // bright either way, as it reflects nothing; polished, it glints and mirrors the sky looking towards the low sun.
    let mut look = |finishes: Vec<voxear_render::VoxelFinish>, towards_sun: bool, name: &str| {
        let mut world = field(false);
        for volume in world.query::<&mut VoxelVolume>() {
            volume.finishes = finishes.clone();
        }
        let quarter = std::f32::consts::FRAC_PI_2;
        let (x, yaw) = if towards_sun { (15.5, -quarter) } else { (0.5, quarter) };
        for (_, place) in world.query::<(&Camera, &mut Transform)>() {
            place.position = Vec3::new(x, 2.0, 8.0);
            place.rotation = Quat::from_rotation_y(yaw) * Quat::from_rotation_x(6f32.to_radians());
        }
        let pixels = render(&mut renderer, &world, 4);
        keep_image(name, &pixels);
        // The ground's mean in the lower half, either side of the pillar and its shadow in the middle.
        let (mut sum, mut count) = (0i64, 0i64);
        for y in (HEIGHT / 2..HEIGHT).step_by(2) {
            for x in (0..WIDTH).step_by(2).filter(|x| *x < WIDTH / 3 || *x > WIDTH * 2 / 3) {
                let [r, g, b] = rgb_at(&pixels, x, y);
                if g > r && g > b {
                    sum += i64::from(r + g + b);
                    count += 1;
                }
            }
        }
        assert!(count > 1000, "{name}: ground in view: {count}");
        sum as f32 / count as f32
    };
    let towards = look(Vec::new(), true, "matte towards the sun.png");
    let away = look(Vec::new(), false, "matte away.png");
    let grass = VoxelMaterial::Grass;
    let polished = vec![voxear_render::VoxelFinish { material: grass, roughness: 0.3, reflectivity: 1.0 }];
    let shiny = look(polished.clone(), true, "polished towards the sun.png");
    let shiny_away = look(polished, false, "polished away.png");
    eprintln!("matte towards the sun {towards:.1}, away {away:.1}; polished {shiny:.1}, away {shiny_away:.1}");
    assert!((towards / away - 1.0).abs() < 0.04, "matte: towards the sun {towards:.1}, away {away:.1}");
    assert!(shiny > towards * 1.1, "polished glints towards the sun: {shiny:.1} against {towards:.1}");
}

#[test]
#[ignore = "pictures for looking at: VOXEAR_TEST_OUTPUT"]
fn look_low_over_hills_and_into_a_wood_towards_the_sun_and_away() {
    let Some(mut renderer) = renderer() else { return };
    let hills = Arc::new(without_rivers(&starter("Rolling Hills")));
    for (wood, name) in [(false, "hills"), (true, "wood")] {
        for (yaw, side) in [(-std::f32::consts::FRAC_PI_2, "towards the sun"), (std::f32::consts::FRAC_PI_2, "away")] {
            let view = generated_view(hills.clone(), 8.0, 8.0, 1.7, 4.0);
            let mut scene = if wood { with_trees(view) } else { view };
            for (_, place) in scene.query::<(&Camera, &mut Transform)>() {
                place.rotation = Quat::from_rotation_y(yaw) * Quat::from_rotation_x(4f32.to_radians());
            }
            scene.insert_resource(PostProcess::neutral());
            let pixels = render(&mut renderer, &scene, 30);
            keep_image(&format!("{name} {side}.png"), &pixels);
        }
    }
}

#[test]
fn an_endless_volume_shows_its_ground_past_its_last_ring_as_far_as_its_horizon() {
    let Some(mut renderer) = renderer() else { return };
    // Rings to 200 m, looking out across the land just under level: past 200 m the sky, or the horizon's ground.
    let view = |horizon: f32| {
        let mut scene = far_view(24.0, 200.0, 2.0);
        for volume in scene.query::<&mut VoxelVolume>() {
            volume.horizon = horizon;
        }
        scene
    };
    let bare = render(&mut renderer, &view(0.0), 3);
    let far = render(&mut renderer, &view(3000.0), 3);
    keep_image("horizon none.png", &bare);
    keep_image("horizon to 3 km.png", &far);
    // Ground is green or brown, warmer than it is blue; the sky and the haze are not.
    let ground = |pixels: &[u8]| {
        (0..HEIGHT)
            .step_by(2)
            .flat_map(|y| (0..WIDTH).step_by(2).map(move |x| (x, y)))
            .filter(|&(x, y)| {
                let [r, g, b] = rgb_at(pixels, x, y);
                g.max(r) > b + 6
            })
            .count()
    };
    let (none, with) = (ground(&bare), ground(&far));
    let all = (HEIGHT / 2 * WIDTH / 2) as usize;
    eprintln!("ground in {none} of {all} samples without a horizon, {with} with");
    assert!(with > none + all / 50, "the horizon carries the ground on past the rings: {none} → {with} of {all}");
    // What the rings draw is the same either way: the lowest rows, all near ground, hardly change.
    let low = |pixels: &[u8]| tones(pixels)[tones(pixels).len() - 8..].to_vec();
    let (a, b) = (low(&bare), low(&far));
    let most = a.iter().zip(&b).map(|(a, b)| (0..3).map(|k| (a[k] - b[k]).abs()).max().unwrap()).max().unwrap();
    assert!(most < 12, "the rings' ground is as it was: tones differ by {most}");
}

#[test]
fn an_endless_volumes_horizon_carries_its_rivers_and_lakes_past_its_last_ring() {
    let Some(mut renderer) = renderer() else { return };
    let rivered = Arc::new(starter("Rolling Hills"));
    let ([x, z], water, _) = river_in(&rivered, 2.0);
    // From 1.2 km south of deep water, 120 m up, looking north at it: rings to 150 m, out of sight under the view, the
    // horizon past them, with its generator's rivers and without.
    let view = |world: Arc<WorldGen>| {
        let mut scene = generated_view(world, x, z + 1200.0, 120.0, 5.0);
        for volume in scene.query::<&mut VoxelVolume>() {
            volume.reach = 24.0;
            volume.distance = 150.0;
            volume.horizon = 3000.0;
        }
        scene
    };
    let wet = render(&mut renderer, &view(rivered.clone()), 3);
    let dry = render(&mut renderer, &view(Arc::new(rivered.without_rivers())), 3);
    keep_image("horizon with rivers.png", &wet);
    keep_image("horizon without rivers.png", &dry);
    // Its water holds the sky, bluer than the ground it lies on.
    let blue = |pixels: &[u8], x: u32, y: u32| {
        let [r, _, b] = rgb_at(pixels, x, y);
        b - r
    };
    let bluer: Vec<(u32, u32)> = (0..HEIGHT)
        .flat_map(|y| (0..WIDTH).map(move |x| (x, y)))
        .filter(|&(x, y)| blue(&wet, x, y) > blue(&dry, x, y) + 12)
        .collect();
    // Looking along the horizon's grid, every pixel down the middle meets its ground, as those beside them do.
    let middle = WIDTH / 2 - 1;
    let missed = (HEIGHT / 2..HEIGHT * 7 / 8)
        .filter(|&y| {
            let grey = |x: u32| {
                let [r, g, b] = rgb_at(&dry, x, y);
                g - r.max(b)
            };
            grey(middle) + 30 < grey(middle - 3).min(grey(middle + 3))
        })
        .count();
    assert_eq!(missed, 0, "rows down the middle where the walk along the grid ran out");
    eprintln!("water {water:.1} m high at {x} {z}: {} pixels bluer with the rivers", bluer.len());
    assert!(bluer.len() > 600, "the horizon shows the water: {} pixels", bluer.len());
}

#[test]
fn deep_in_an_endless_volumes_river_its_water_is_as_lit_with_the_gi_as_without() {
    let Some(mut renderer) = renderer() else { return };
    let rivered = Arc::new(starter("Rolling Hills"));
    let ([x, z], water, bed) = river_in(&rivered, 2.0);
    // Looking level from just over the river's bed, two metres and more under its top.
    let lit = [false, true].map(|gi| {
        let mut scene = generated_view(rivered.clone(), x, z, 0.3, 0.0);
        let anti_aliasing = AntiAliasing { mode: AntiAliasingMode::Off, ..AntiAliasing::default() };
        let global_illumination = GlobalIllumination { enabled: gi, ..Default::default() };
        scene.insert_resource(PostProcess { anti_aliasing, global_illumination, ..PostProcess::neutral() });
        let pixels = render(&mut renderer, &scene, 60);
        keep_image(&format!("deep in a river, gi {gi}.png"), &pixels);
        pixels.chunks(4).map(|p| f64::from(p[0]) + f64::from(p[1]) + f64::from(p[2])).sum::<f64>()
            / (pixels.len() / 4) as f64
    });
    eprintln!("{:.2} m under the river's top: {:.1} without the GI, {:.1} with it", water - bed - 0.3, lit[0], lit[1]);
    // The GI's probes under the water hold little light; the water's own is the light falling on its top.
    assert!(lit[1] > lit[0] * 0.6, "{:.1} with the GI against {:.1} without", lit[1], lit[0]);
}

#[test]
fn columns_kept_on_disk_are_put_back_as_made_and_made_again_where_an_edit_reaches() {
    // Rolling Hills in rings with a ball carved out under the camera. Made once, every column is kept on disk; a second
    // renderer puts them back in place of making them, voxel for voxel the same. A second ball carved changes the
    // edits that reach its columns: those are made again, and a third renderer puts back none made before it.
    let folder = std::env::temp_dir().join(format!("voxear-kept-columns-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    let mut scene = far_view(48.0, 400.0, 50.0);
    let entity = scene.query_ref::<(voxear_ecs::Entity, &VoxelVolume)>().into_iter().next().unwrap().0;
    let carve = |scene: &mut World, x: f32| {
        for volume in scene.query::<&mut VoxelVolume>() {
            volume.edits.push(VoxelEdit::ball(Vec3::new(x, 24.0, 8.0), 2.0, None));
        }
    };
    carve(&mut scene, 8.0);
    // Two columns of voxels, through each ball's middle, as the GPU holds them.
    let cells: Vec<[i32; 3]> = [128, 320].into_iter().flat_map(|x| (0..768).map(move |y| [x, y, 128])).collect();
    let made = |kept: bool, scene: &World| {
        let mut renderer = renderer()?;
        if kept {
            renderer.keep_voxel_columns_in(Some(folder.clone()));
        }
        let pixels = render(&mut renderer, scene, 3);
        let held = renderer.voxels_on_gpu(entity, &cells).unwrap().expect("an endless volume").0;
        voxear_render::voxel_columns::wait_for_columns();
        Some((renderer.voxel_columns_put_back(), held, pixels, renderer))
    };
    let Some((first_back, first_held, first, renderer)) = made(true, &scene) else { return };
    drop(renderer);
    let kept = std::fs::read_dir(&folder).map_or(0, |folders| folders.count());
    assert_eq!(first_back, 0, "nothing kept before");
    assert!(kept > 0, "every ring keeps its columns in a folder of its own");
    let (back, held, pixels, renderer) = made(true, &scene).unwrap();
    drop(renderer);
    eprintln!("put back {back} columns of {kept} rings kept");
    assert!(back > 100, "the columns kept are put back: {back}");
    // Voxel for voxel: the pictures differ a little, as the grass sways with the time each takes to load.
    assert_eq!(held, first_held, "the voxels put back are those made");
    keep_image("kept columns, made.png", &first);
    keep_image("kept columns, put back.png", &pixels);
    // The second ball: its columns are made again, by what reaches them now.
    carve(&mut scene, 20.0);
    let (again, held, _, renderer) = made(true, &scene).unwrap();
    drop(renderer);
    let (_, fresh, _, _) = made(false, &scene).unwrap();
    assert!(again > 100, "the columns the new ball does not reach are put back: {again}");
    assert_eq!(held, fresh, "the columns the new ball reaches are made again, not put back as they were");
    let carved = |held: &[u32], x: usize| held[x * 768 + 24 * 16];
    assert_eq!((carved(&held, 0), carved(&held, 1)), (0, 0), "both balls carved out");
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn a_game_reading_a_bake_holds_only_the_edits_and_prints_of_the_columns_it_makes_from_edits() {
    // Rolling Hills in rings with a hut printed under the camera and two larger prints far off, baked. A game's renderer
    // reads every column from the bake and holds no edit and no print on the GPU. A ball dug through the hut's wall,
    // as a player digs, makes the columns round it from edits: the renderer then holds the hut and the ball, not the
    // prints far off, and its voxels are those of a renderer holding every edit.
    let folder = std::env::temp_dir().join(format!("voxear-held-edits-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    let mut scene = far_view(48.0, 400.0, 50.0);
    let (entity, volume) = scene
        .query_ref::<(voxear_ecs::Entity, &VoxelVolume)>()
        .into_iter()
        .map(|(entity, volume)| (entity, volume.clone()))
        .next()
        .unwrap();
    let ground = |x: f32, z: f32| {
        voxear_render::voxel_raycast(&volume, Vec3::ZERO, Vec3::new(x, 60.0, z), -Vec3::Y, 64.0)
            .expect("the ground")
            .point
    };
    // A hut 3 m a side and 2.5 m tall, a voxel's shell with a door, its origin at the middle of its foot; and a tower
    // of another stone, three times as large.
    let shell = |side: u32, tall: u32, colours: Vec<[u8; 4]>| {
        let half = side as f32 * 0.5;
        let settings = VoxelPrintSettings::default();
        Arc::new(VoxelPrint::from_voxels([side, tall, side], 16, Vec3::new(half, 0.0, half), colours, settings, |c| {
            let wall = c[0] == 0 || c[0] == side - 1 || c[2] == 0 || c[2] == side - 1;
            u8::from(wall) + u8::from(c[1] == tall - 1) * (2 - u8::from(wall))
        }))
    };
    let hut = shell(48, 40, vec![[180, 150, 110, 255], [90, 60, 40, 255]]);
    let tower = shell(144, 120, vec![[120, 120, 130, 255], [60, 40, 40, 255]]);
    let at = ground(12.0, 12.0);
    let edits = vec![
        VoxelEdit::printed(tower.clone(), ground(150.0, 40.0), Quat::IDENTITY),
        VoxelEdit::printed(hut.clone(), at, Quat::IDENTITY),
        VoxelEdit::printed(tower, ground(-120.0, 200.0), Quat::from_rotation_y(0.5)),
    ];
    scene.query::<&mut VoxelVolume>().into_iter().next().unwrap().edits = VoxelEdits::from(edits);
    // A slice of voxels across the hut through its middle, as the GPU holds them.
    let [cx, cy, cz] = [at.x, at.y, at.z].map(|a| (a * 16.0).round() as i32);
    let cells: Vec<[i32; 3]> = (cx - 40..cx + 40).flat_map(|x| (cy - 16..cy + 56).map(move |y| [x, y, cz])).collect();
    let prints_held = |renderer: &Renderer| -> u64 {
        renderer.gpu_memory().allocations.iter().filter(|(name, _)| name == "voxel world prints").map(|(_, b)| b).sum()
    };
    // A GPU shared with an open editor or a game may have too little memory for every ring: cut to fit, the game's
    // rings are not the ones baked, and it finds almost nothing to read. Said as such, not as a bake not read.
    let whole = |renderer: &Renderer, which: &str| {
        let cuts = renderer.memory_use().cuts;
        assert!(
            cuts.is_empty(),
            "too little GPU memory for this test: the {which}'s rings were cut to fit ({}); run it with less else on the GPU",
            cuts.join("; ")
        );
    };
    // Every ring baked, as the editor bakes the level for its game.
    let Some(mut editor) = renderer() else { return };
    editor.keep_voxel_columns_in(Some(folder.clone()));
    render(&mut editor, &scene, 1);
    editor.bake_voxel_volume(&scene, entity, 0, None).expect("the bake starts");
    let started = std::time::Instant::now();
    let mut time = 0.0;
    while !editor.voxel_bake().is_some_and(|bake| bake.finished) {
        time += 1.0 / 60.0;
        editor.render(&scene, time).expect("frame renders");
        assert!(started.elapsed().as_secs() < 300, "the bake is done within five minutes");
    }
    whole(&editor, "editor");
    assert_eq!(editor.voxel_bake().unwrap().error, None);
    voxear_render::voxel_columns::wait_for_columns();
    let every = editor.stats().voxels;
    assert_eq!(every.edits_held, every.edits, "the editor holds every edit");
    // The game: every column read from the bake, no edit or print held.
    let mut game = renderer().unwrap();
    game.keep_voxel_columns_in(Some(folder.clone()));
    game.hold_voxel_edits_where_made(true);
    let read = render(&mut game, &scene, 3);
    keep_image("held edits, read from the bake.png", &read);
    whole(&game, "game");
    let counts = game.stats().voxels;
    eprintln!(
        "read from the bake: {} columns put back, {} of {} edits held, {} bytes of prints against the editor's {}",
        game.voxel_columns_put_back(),
        counts.edits_held,
        counts.edits,
        prints_held(&game),
        prints_held(&editor)
    );
    assert!(game.voxel_columns_put_back() > 100, "the game reads the bake");
    assert_eq!(counts.edits_held, 0, "no column made from edits");
    assert_eq!(prints_held(&game), 0, "no print held");
    let before = game.voxels_on_gpu(entity, &cells).unwrap().unwrap().0;
    let made = editor.voxels_on_gpu(entity, &cells).unwrap().unwrap().0;
    assert_eq!(before, made, "the hut read from the bake as the editor made it");
    // A player digs a ball through the hut's wall.
    for volume in scene.query::<&mut VoxelVolume>() {
        volume.edits.push(VoxelEdit::ball(at + Vec3::new(1.4, 1.0, 0.0), 0.8, None));
    }
    let dug = render(&mut game, &scene, 3);
    render(&mut editor, &scene, 3);
    keep_image("held edits, dug.png", &dug);
    let counts = game.stats().voxels;
    let after = game.voxels_on_gpu(entity, &cells).unwrap().unwrap().0;
    let made = editor.voxels_on_gpu(entity, &cells).unwrap().unwrap().0;
    eprintln!(
        "dug: {} of {} edits held, {} bytes of prints against the editor's {}",
        counts.edits_held,
        counts.edits,
        prints_held(&game),
        prints_held(&editor)
    );
    assert!(before != after, "the dig shows");
    assert_eq!(after, made, "the dug hut is the editor's, voxel for voxel");
    assert!(counts.edits_held > 0 && counts.edits_held < counts.edits, "only the edits round the dig held");
    assert!(prints_held(&game) > 0 && prints_held(&game) < prints_held(&editor), "the hut held, not the towers");
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn a_ring_holds_the_prints_round_its_window_alone_and_takes_in_the_others_as_its_window_comes_to_them() {
    // Rolling Hills in rings to 800 m with a tower printed 600 m off, past the prints the finest ring holds, which
    // reaches 234 m. No ring holds the tower whole: the rings that reach it hold it halved. The camera taken over the
    // tower, the finest ring takes it in and makes the columns round it as a renderer started there does, voxel for
    // voxel.
    let mut scene = far_view(48.0, 800.0, 50.0);
    let (entity, volume) = scene
        .query_ref::<(voxear_ecs::Entity, &VoxelVolume)>()
        .into_iter()
        .map(|(entity, volume)| (entity, volume.clone()))
        .next()
        .unwrap();
    let ground = |x: f32, z: f32| {
        voxear_render::voxel_raycast(&volume, Vec3::ZERO, Vec3::new(x, 60.0, z), -Vec3::Y, 64.0)
            .expect("the ground")
            .point
    };
    // A tower 9 m a side and 7.5 m tall, a voxel's shell, its origin at the middle of its foot.
    let (side, tall) = (144u32, 120u32);
    let half = side as f32 * 0.5;
    let colours = vec![[120, 120, 130, 255], [60, 40, 40, 255]];
    let tower = Arc::new(VoxelPrint::from_voxels(
        [side, tall, side],
        16,
        Vec3::new(half, 0.0, half),
        colours,
        VoxelPrintSettings::default(),
        |c| {
            let wall = c[0] == 0 || c[0] == side - 1 || c[2] == 0 || c[2] == side - 1;
            u8::from(wall) + u8::from(c[1] == tall - 1) * (2 - u8::from(wall))
        },
    ));
    let at = ground(600.0, 8.0);
    scene.query::<&mut VoxelVolume>().into_iter().next().unwrap().edits =
        VoxelEdits::from(vec![VoxelEdit::printed(tower.clone(), at, Quat::IDENTITY)]);
    // Rings to 800 m take longer to make than `render` waits.
    let made = |renderer: &mut Renderer, scene: &World| {
        let started = std::time::Instant::now();
        let mut time = 0.0;
        while time < 0.1 || renderer.voxel_volumes_making() {
            time += 1.0 / 60.0;
            renderer.render(scene, time).expect("frame renders");
            assert!(started.elapsed().as_secs() < 300, "the volume is made within five minutes");
        }
        eprintln!("made in {:.1} s", started.elapsed().as_secs_f32());
        renderer.read_pixels().expect("pixels").2
    };
    let prints = |renderer: &Renderer| -> Vec<u64> {
        let memory = renderer.gpu_memory();
        memory.allocations.iter().filter(|(name, _)| name == "voxel world prints").map(|(_, b)| *b).collect()
    };
    let Some(mut renderer) = renderer() else { return };
    made(&mut renderer, &scene);
    let cuts = renderer.memory_use().cuts;
    if !cuts.is_empty() {
        return eprintln!("skipping: other programs hold the GPU's memory, its rings cut: {cuts:?}");
    }
    let far = prints(&renderer);
    eprintln!("the tower, {} bytes, held far off as {far:?}", tower.bytes());
    assert!(far.iter().any(|&b| b > 1024), "a ring that reaches the tower holds it");
    assert!(far.iter().all(|&b| (b as usize) < tower.bytes() / 2), "held halved, never whole: {far:?}");
    // Over the tower.
    let over = |scene: &mut World| {
        let camera = scene.query::<(&Camera, &mut Transform)>().into_iter().next().unwrap().1;
        camera.position = Vec3::new(at.x, at.y + 40.0, at.z - 30.0);
    };
    over(&mut scene);
    made(&mut renderer, &scene);
    let near = prints(&renderer);
    eprintln!("over the tower: {near:?}");
    assert!(near.iter().any(|&b| b as usize >= tower.bytes()), "the finest ring holds the tower whole");
    let [cx, cy, cz] = [at.x, at.y, at.z].map(|a| (a * 16.0).round() as i32);
    let cells: Vec<[i32; 3]> = (cx - 90..cx + 90).flat_map(|x| (cy - 16..cy + 136).map(move |y| [x, y, cz])).collect();
    let came = renderer.voxels_on_gpu(entity, &cells).unwrap().unwrap().0;
    drop(renderer);
    let mut fresh = self::renderer().unwrap();
    let picture = made(&mut fresh, &scene);
    keep_image("prints round the window, over the tower.png", &picture);
    let started = fresh.voxels_on_gpu(entity, &cells).unwrap().unwrap().0;
    // Through its middle: its two walls and its roof, 384 voxels, and the ground.
    let walls = cells.iter().zip(&came).filter(|(c, v)| **v != 0 && c[1] >= cy + 8).count();
    eprintln!("{walls} voxels made a voxel over the ground or higher");
    assert!(walls >= 300, "the tower's walls are made: {walls} voxels");
    assert_eq!(came, started, "made as where the renderer started over it");
}

#[test]
fn a_ring_walking_to_a_print_takes_it_in_ahead_and_makes_it_as_a_renderer_started_there() {
    // As above, but walked to: the prints round where the window is going are made off the frame while it moves and
    // taken in before its columns need them, and the tower comes out as where the renderer started over it.
    let mut scene = far_view(48.0, 800.0, 50.0);
    let (entity, volume) = scene
        .query_ref::<(voxear_ecs::Entity, &VoxelVolume)>()
        .into_iter()
        .map(|(entity, volume)| (entity, volume.clone()))
        .next()
        .unwrap();
    let ground = |x: f32, z: f32| {
        voxear_render::voxel_raycast(&volume, Vec3::ZERO, Vec3::new(x, 60.0, z), -Vec3::Y, 64.0)
            .expect("the ground")
            .point
    };
    let (side, tall) = (144u32, 120u32);
    let half = side as f32 * 0.5;
    let tower = Arc::new(VoxelPrint::from_voxels(
        [side, tall, side],
        16,
        Vec3::new(half, 0.0, half),
        vec![[120, 120, 130, 255], [60, 40, 40, 255]],
        VoxelPrintSettings::default(),
        |c| {
            let wall = c[0] == 0 || c[0] == side - 1 || c[2] == 0 || c[2] == side - 1;
            u8::from(wall) + u8::from(c[1] == tall - 1) * (2 - u8::from(wall))
        },
    ));
    let at = ground(600.0, 8.0);
    scene.query::<&mut VoxelVolume>().into_iter().next().unwrap().edits =
        VoxelEdits::from(vec![VoxelEdit::printed(tower.clone(), at, Quat::IDENTITY)]);
    let mut time = 0.0;
    let made = |renderer: &mut Renderer, scene: &World, time: &mut f32| {
        let started = std::time::Instant::now();
        let until = *time + 0.1;
        while *time < until || renderer.voxel_volumes_making() {
            *time += 1.0 / 60.0;
            renderer.render(scene, *time).expect("frame renders");
            assert!(started.elapsed().as_secs() < 300, "the volume is made within five minutes");
        }
    };
    let over = |scene: &mut World, x: f32| {
        let camera = scene.query::<(&Camera, &mut Transform)>().into_iter().next().unwrap().1;
        camera.position = Vec3::new(x, at.y + 40.0, at.z - 30.0);
    };
    let Some(mut renderer) = renderer() else { return };
    made(&mut renderer, &scene, &mut time);
    if !renderer.memory_use().cuts.is_empty() {
        return eprintln!("skipping: other programs hold the GPU's memory, its rings cut");
    }
    // Ten metres a frame, as a fast flight goes, three frames at each.
    for step in 0..=60 {
        over(&mut scene, step as f32 * at.x / 60.0);
        for _ in 0..3 {
            time += 1.0 / 60.0;
            renderer.render(&scene, time).expect("frame renders");
        }
    }
    made(&mut renderer, &scene, &mut time);
    let [cx, cy, cz] = [at.x, at.y, at.z].map(|a| (a * 16.0).round() as i32);
    let cells: Vec<[i32; 3]> = (cx - 90..cx + 90).flat_map(|x| (cy - 16..cy + 136).map(move |y| [x, y, cz])).collect();
    let came = renderer.voxels_on_gpu(entity, &cells).unwrap().unwrap().0;
    drop(renderer);
    let mut fresh = self::renderer().unwrap();
    made(&mut fresh, &scene, &mut 0.0);
    let started = fresh.voxels_on_gpu(entity, &cells).unwrap().unwrap().0;
    let walls = cells.iter().zip(&came).filter(|(c, v)| **v != 0 && c[1] >= cy + 8).count();
    assert!(walls >= 300, "the tower's walls are made: {walls} voxels");
    assert_eq!(came, started, "made as where the renderer started over it");
}

#[test]
fn a_bake_whose_columns_cannot_be_kept_still_finishes_making_each_once() {
    // A bake over a square of the full detail, 256 columns, kept in a folder that cannot be written: under a file.
    // No column it makes can be kept, so each is made once and the bake finishes; it made the same 32 again and again
    // before, standing still with no error.
    let Some(mut renderer) = renderer() else { return };
    let scene = far_view(48.0, 400.0, 50.0);
    let blocker = std::env::temp_dir().join(format!("voxear-bake-blocked-{}", std::process::id()));
    std::fs::write(&blocker, b"a file, not a folder").unwrap();
    renderer.keep_voxel_columns_in(Some(blocker.join("columns")));
    render(&mut renderer, &scene, 1);
    let entity = scene.query_ref::<(voxear_ecs::Entity, &VoxelVolume)>().into_iter().next().unwrap().0;
    renderer.bake_voxel_volume(&scene, entity, 0, Some([0.0, 0.0, 64.0, 64.0])).expect("a bake starts");
    let started = std::time::Instant::now();
    while !renderer.bake_voxel_volume_for(&scene, 0.25) {
        assert!(started.elapsed().as_secs() < 120, "the bake moves on: {:?}", renderer.voxel_bake());
    }
    let bake = renderer.voxel_bake().expect("a bake");
    eprintln!("baked {} of {} columns in {:.1} s", bake.done, bake.total, started.elapsed().as_secs_f32());
    assert!(bake.error.is_none() && !bake.stopped, "{bake:?}");
    assert_eq!(bake.done, bake.total);
    let _ = std::fs::remove_file(&blocker);
}

/// Two posts 1.5 m tall printed on flat ground, each with a spray of leaves
/// reaching 2 m out along X from its top: the left one's leaves sway at 1,
/// the right one's keep still. Seen from the south, a little above, with a
/// Wind Zone of `wind` blowing along X and, where given, something pushing
/// through the plants at `pusher`; the sun `sun` (towards it). The picture
/// after `frames` frames.
fn swaying_prints(renderer: &mut Renderer, wind: f32, pusher: Option<Vec3>, sun: Vec3, frames: u32) -> Vec<u8> {
    use voxear_render::FoliageInteraction;
    let post = [220, 200, 30, 255];
    let leaf = [210, 40, 170, 255];
    let print = |sway: f32| {
        let mut settings = VoxelPrintSettings::default();
        settings.materials =
            vec![VoxelPrintMaterial { colour: [leaf[0], leaf[1], leaf[2]], sway, ..Default::default() }];
        Arc::new(VoxelPrint::from_voxels([36, 26, 4], 16, Vec3::new(2.0, 0.0, 2.0), vec![post, leaf], settings, |c| {
            if c[0] < 3 && (1..3).contains(&c[2]) && c[1] < 24 {
                1
            } else if c[0] >= 3 && (20..24).contains(&c[1]) {
                2
            } else {
                0
            }
        }))
    };
    let mut world = World::new();
    let ground = VoxelGround { height: 2.0, hills: 0.0, grass: 0.0, flowers: 0.0, ..VoxelGround::default() };
    let edits = VoxelEdits::from(vec![
        VoxelEdit::printed(print(1.0), Vec3::new(10.0, 2.0, 12.0), Quat::IDENTITY),
        VoxelEdit::printed(print(0.0), Vec3::new(14.0, 2.0, 12.0), Quat::IDENTITY),
    ]);
    let volume = VoxelVolume {
        size: Vec3::new(16.0, 12.0, 16.0),
        ground: Some(ground),
        endless: true,
        reach: 32.0,
        edits,
        ..VoxelVolume::default()
    };
    world.spawn((volume, Transform::default()));
    let view = Quat::from_rotation_x(0.2);
    world.spawn((Camera::default(), Transform::new(Vec3::new(13.0, 4.5, 7.0), view, Vec3::ONE)));
    let towards = Quat::from_rotation_arc(Vec3::Z, -sun.normalize());
    world.spawn((Light::directional(Vec3::ONE, 4.0), Transform::new(Vec3::ZERO, towards, Vec3::ONE)));
    let blowing = WindZone { strength: wind, gusts: 0.0, ..WindZone::default() };
    world.spawn((blowing, Transform::new(Vec3::ZERO, Quat::from_rotation_y(std::f32::consts::FRAC_PI_2), Vec3::ONE)));
    if let Some(at) = pusher {
        world.spawn((FoliageInteraction { radius: 1.2, strength: 1.0 }, Transform::from_position(at)));
    }
    world.insert_resource(Sky { ambient: 1.0, ..Sky::default() });
    let mut post_process = PostProcess::neutral();
    post_process.anti_aliasing =
        AntiAliasing { mode: AntiAliasingMode::Off, sharpness: 0.0, ..AntiAliasing::default() };
    world.insert_resource(post_process);
    render(renderer, &world, frames)
}

/// Across the picture's left half (the print that sways) or right half (the
/// one that keeps still), the mean place along X of the pixels `kind` picks,
/// and how many there are.
fn mean_x(pixels: &[u8], right: bool, kind: impl Fn([i32; 3]) -> bool) -> (f32, usize) {
    let (mut sum, mut count) = (0.0, 0usize);
    let columns = if right { WIDTH / 2..WIDTH } else { 0..WIDTH / 2 };
    for y in 0..HEIGHT {
        for x in columns.clone() {
            if kind(rgb_at(pixels, x, y)) {
                sum += x as f32;
                count += 1;
            }
        }
    }
    (sum / count.max(1) as f32, count)
}

#[test]
fn a_prints_leaves_sway_in_the_wind_and_part_round_a_pusher_fixed_to_their_wood() {
    let Some(mut renderer) = renderer() else { return };
    let leaves = |p: [i32; 3]| p[0] > p[1] + 60 && p[2] > p[1] + 50;
    let wood = |p: [i32; 3]| p[0] > p[2] + 80 && p[1] > p[2] + 80;
    let sun = Vec3::new(0.3, 0.8, -0.5);
    let calm = swaying_prints(&mut renderer, 0.0, None, sun, 4);
    let windy = swaying_prints(&mut renderer, 3.0, None, sun, 4);
    // Pushed from past the spray's tip, with no wind.
    let pushed = swaying_prints(&mut renderer, 0.0, Some(Vec3::new(12.6, 3.4, 12.0)), sun, 40);
    keep_image("print leaves calm.png", &calm);
    keep_image("print leaves windy.png", &windy);
    keep_image("print leaves pushed.png", &pushed);
    for (right, name) in [(false, "swaying"), (true, "still")] {
        let (c, w, p) = (mean_x(&calm, right, leaves), mean_x(&windy, right, leaves), mean_x(&pushed, right, leaves));
        eprintln!("{name} leaves: calm {c:?}, windy {w:?}, pushed {p:?}");
        assert!(c.1 > 500, "{name}: the leaves are seen: {c:?}");
    }
    let shift = |pixels: &[u8], right: bool, kind: &dyn Fn([i32; 3]) -> bool| {
        mean_x(pixels, right, kind).0 - mean_x(&calm, right, kind).0
    };
    // Downwind along X, and away from the pusher back along it.
    assert!(shift(&windy, false, &leaves) > 1.0, "the leaves sway downwind: {}", shift(&windy, false, &leaves));
    assert!(shift(&pushed, false, &leaves) < -1.0, "and part round the pusher: {}", shift(&pushed, false, &leaves));
    // Their wood stays where it is, and the print whose leaves keep still keeps still all through.
    for pixels in [&windy, &pushed] {
        assert!(shift(pixels, false, &wood).abs() < 0.3, "the wood keeps still: {}", shift(pixels, false, &wood));
        assert!(
            shift(pixels, true, &leaves).abs() < 0.3,
            "the still leaves keep still: {}",
            shift(pixels, true, &leaves)
        );
    }
}

#[test]
fn a_prints_leaves_let_the_sun_through_as_a_volumes_own_do() {
    let Some(mut renderer) = renderer() else { return };
    // The sun low behind the sprays, from the north: what is seen of them is their side in their own shade.
    let leaves = |p: [i32; 3]| p[0] > p[1] + 30 && p[2] > p[1] + 20;
    let pixels = swaying_prints(&mut renderer, 0.0, None, Vec3::new(0.0, 0.35, 1.0), 4);
    keep_image("print leaves against the sun.png", &pixels);
    let bright = |right: bool| {
        let (mut sum, mut count) = (0i64, 0i64);
        let columns = if right { WIDTH / 2..WIDTH } else { 0..WIDTH / 2 };
        for y in 0..HEIGHT {
            for x in columns.clone() {
                let p = rgb_at(&pixels, x, y);
                if leaves(p) {
                    sum += i64::from(p[0] + p[1] + p[2]);
                    count += 1;
                }
            }
        }
        assert!(count > 300, "leaves seen: {count}");
        sum as f32 / count as f32
    };
    let (through, solid) = (bright(false), bright(true));
    eprintln!("leaves against the sun: {through:.1} as foliage, {solid:.1} as solid");
    assert!(through > solid * 1.15, "the sun comes through foliage: {through:.1} against {solid:.1}");
}

/// An endless volume with neither its own ground nor a generator, 16 m tall
/// with rings out to 400 m, `edits` made in it, seen from `camera`.
fn empty_endless(edits: Vec<VoxelEdit>, camera: Transform) -> World {
    let mut world = World::new();
    let volume = VoxelVolume {
        size: Vec3::new(16.0, 16.0, 16.0),
        ground: None,
        endless: true,
        reach: 24.0,
        distance: 400.0,
        edits: VoxelEdits::from(edits),
        ..VoxelVolume::default()
    };
    world.spawn((volume, Transform::default()));
    world.spawn((Camera::default(), camera));
    let towards_sun = Vec3::new(-35f32.to_radians().cos(), 35f32.to_radians().sin(), 0.3).normalize();
    let sun = Quat::from_rotation_arc(Vec3::Z, -towards_sun);
    world.spawn((Light::directional(Vec3::ONE, 3.0), Transform::new(Vec3::ZERO, sun, Vec3::ONE)));
    world.insert_resource(Sky { ambient: 0.3, ..Sky::default() });
    let anti_aliasing = AntiAliasing { mode: AntiAliasingMode::Off, ..AntiAliasing::default() };
    world.insert_resource(PostProcess { anti_aliasing, ..PostProcess::neutral() });
    world
}

#[test]
fn an_endless_volume_with_no_ground_is_empty_until_edits_build_in_it() {
    let Some(mut renderer) = renderer() else { return };
    let down = Transform::new(Vec3::new(8.0, 14.0, 8.0), Quat::from_rotation_x(std::f32::consts::FRAC_PI_2), Vec3::ONE);
    let out = Transform::new(Vec3::new(8.0, 8.0, 8.0), Quat::from_rotation_x(12f32.to_radians()), Vec3::ONE);
    // The sky alone, with no volume.
    let mut nothing = empty_endless(Vec::new(), down.clone());
    let volume = nothing.query::<(voxear_ecs::Entity, &VoxelVolume)>().into_iter().next().unwrap().0;
    nothing.despawn(volume);
    let sky = render(&mut renderer, &nothing, 3);
    // Empty, and with a ball carved at its bottom, which leaves no floor there: the sky, as with no volume.
    let carved = VoxelEdit::ball(Vec3::new(3.0, 0.5, 12.0), 1.0, None);
    let mut world = empty_endless(vec![carved.clone()], down.clone());
    let empty = render(&mut renderer, &world, 3);
    keep_image("empty volume from above.png", &empty);
    let unlike = |pixels: &[u8], skip: &dyn Fn(u32, u32) -> bool| {
        (0..HEIGHT)
            .step_by(4)
            .flat_map(|y| (0..WIDTH).step_by(4).map(move |x| (x, y)))
            .filter(|&(x, y)| {
                !skip(x, y) && (0..3).any(|i| (rgb_at(pixels, x, y)[i] - rgb_at(&sky, x, y)[i]).abs() > 6)
            })
            .count()
    };
    assert_eq!(unlike(&empty, &|_, _| false), 0, "nothing but sky");
    let volume = world.query::<&VoxelVolume>().into_iter().next().unwrap().clone();
    assert!(voxear_render::voxel_raycast(&volume, Vec3::ZERO, down.position, -Vec3::Y, 100.0).is_none(), "no floor");
    let empty_out = render(&mut renderer, &empty_endless(vec![carved.clone()], out.clone()), 3);
    keep_image("empty volume looking out.png", &empty_out);
    // A rock platform 4 m square and a metre thick, its foot 6 m up, over nothing: drawn where the edit put it, and
    // met by a ray on the CPU; round it, still the sky.
    let platform =
        VoxelEdit::boxed(Vec3::new(8.0, 6.0, 8.0), Vec3::new(4.0, 1.0, 4.0), Quat::IDENTITY, Some(VoxelMaterial::Rock));
    world.query::<&mut VoxelVolume>().into_iter().next().unwrap().edits =
        VoxelEdits::from(vec![carved.clone(), platform.clone()]);
    let built = render(&mut renderer, &world, 3);
    keep_image("platform in an empty volume.png", &built);
    let volume = world.query::<&VoxelVolume>().into_iter().next().unwrap().clone();
    let hit = voxear_render::voxel_raycast(&volume, Vec3::ZERO, down.position, -Vec3::Y, 100.0).expect("the platform");
    assert!((hit.point.y - 7.0).abs() < 1e-3, "{hit:?}");
    let [r, g, b] = rgb_at(&built, WIDTH / 2, HEIGHT / 2);
    let [sr, sg, _] = rgb_at(&sky, WIDTH / 2, HEIGHT / 2);
    assert!((r - g).abs() < 20 && (g - b).abs() < 20 && (r - sr).abs() + (g - sg).abs() > 30, "rock: {r} {g} {b}");
    // The platform is 4 m across seen from 7 m over it: within a third of the picture's height of its middle.
    let (cx, cy) = (WIDTH as i32 / 2, HEIGHT as i32 / 2);
    let near = |x: u32, y: u32| (x as i32 - cx).abs().max((y as i32 - cy).abs()) < HEIGHT as i32 / 3;
    assert_eq!(unlike(&built, &near), 0, "the sky round the platform");
    let built_out = render(&mut renderer, &empty_endless(vec![carved, platform], out), 3);
    keep_image("platform in an empty volume looking out.png", &built_out);
}

#[test]
fn what_is_built_in_an_endless_volume_with_no_ground_collides_and_holds_as_its_anchor_says() {
    use voxear_core::math::IVec3;
    use voxear_render::{VoxelAnchor, VoxelChanges, VoxelSolids, voxel_loosen};
    // Over nothing: a floor of rock 2 m square, its foot 4 m up, and one of planks as large beside it, 8 m up.
    let rock = VoxelEdit::boxed(
        Vec3::new(3.0, 4.0, 3.0),
        Vec3::new(2.0, 0.25, 2.0),
        Quat::IDENTITY,
        Some(VoxelMaterial::Rock),
    );
    let planks = VoxelEdit::boxed(
        Vec3::new(9.0, 8.0, 3.0),
        Vec3::new(2.0, 0.25, 2.0),
        Quat::IDENTITY,
        Some(VoxelMaterial::Planks),
    );
    let volume = VoxelVolume {
        size: Vec3::new(16.0, 16.0, 16.0),
        ground: None,
        endless: true,
        edits: VoxelEdits::from(vec![rock, planks]),
        ..VoxelVolume::default()
    };
    // Collision finds the two floors built and nothing else.
    let solids = VoxelSolids::of(&volume).expect("endless");
    let (low, size) = ([0, 0, 0], [192, 160, 96]);
    let mut solid = vec![false; (size[0] * size[1] * size[2]) as usize];
    solids.fill(low, size, &mut solid);
    let at = |c: [i32; 3]| solid[(c[0] + size[0] * (c[1] + size[1] * c[2])) as usize];
    let count = solid.iter().filter(|&&s| s).count();
    assert_eq!(count, 2 * 32 * 4 * 32, "the two built floors, and no floor at the volume's bottom");
    assert!(!at([10, 0, 10]) && !at([100, 40, 40]));
    assert!(at([48, 64, 48]) && at([144, 128, 48]) && !at([144, 120, 48]), "the rock's and the planks' voxels");
    // A voxel dug from each. Untinted rock holds as earth does with the volume's Anchor as it comes, and the planks,
    // which nothing holds, come loose whole.
    let dug = [IVec3::new(48, 64, 48), IVec3::new(144, 128, 48)];
    let mut changes = VoxelChanges::default();
    for &c in &dug {
        changes.set(c, None);
    }
    let dug_out = VoxelVolume { changes: Arc::new(changes), ..volume };
    let (_, done) = voxel_loosen(&dug_out, &dug);
    assert_eq!(done.pieces.len(), 1, "the planks");
    assert_eq!(done.pieces[0].voxels.len(), 32 * 4 * 32 - 1);
    assert!(done.pieces[0].low.y >= 128, "the planks, not the rock: {:?}", done.pieces[0].low);
    // With everything holding, nothing comes loose.
    let held = VoxelVolume { anchor: VoxelAnchor::Everything, ..dug_out };
    let (_, done) = voxel_loosen(&held, &dug);
    assert!(done.pieces.is_empty() && done.loose == 0);
}

#[test]
fn a_view_of_an_endless_volume_resized_over_and_over_is_drawn_as_before() {
    // Looking out over the ground: the sky, whose pixels keep nothing of the depth pass, as well as the ground.
    let mut scene = ground_from_above(true, 8.0, 8.0);
    for (_, camera) in scene.query::<(&Camera, &mut Transform)>() {
        camera.rotation = Quat::from_rotation_x(8f32.to_radians());
    }
    let Some(mut renderer) = renderer() else { return };
    let before = render(&mut renderer, &scene, 3);
    let mut time = 10.0;
    // Smaller and larger, wide and tall, some of them odd, so what the view keeps is made again and drawn into in part.
    let sizes = [(700, 380), (901, 451), (1200, 500), (1600, 521), (1901, 519), (1300, 651), (333, 777), (320, 180)];
    for (width, height) in sizes.into_iter().cycle().take(sizes.len() * 5).chain([(WIDTH, HEIGHT)]) {
        renderer.resize_output(OutputId::MAIN, width, height).expect("resized");
        for _ in 0..6 {
            time += 1.0 / 60.0;
            renderer.render(&scene, time).expect("frame renders");
        }
        let (drawn_width, drawn_height, _) = renderer.read_pixels().expect("the GPU still draws");
        assert_eq!((drawn_width, drawn_height), (width, height));
    }
    let after = render(&mut renderer, &scene, 3);
    keep_image("voxels before resizing.png", &before);
    keep_image("voxels after resizing.png", &after);
    let apart = before.iter().zip(&after).filter(|(a, b)| a.abs_diff(**b) > 32).count();
    assert!(apart * 100 < before.len(), "{apart} of {} channels differ after resizing", before.len());
}
