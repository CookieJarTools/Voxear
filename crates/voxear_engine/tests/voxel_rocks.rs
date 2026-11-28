//! Floating rocks that can be touched: a rock an endless Voxel Volume hangs
//! gets a body once a walker comes near, a ray from above meets its top, a
//! walker dropped on it stands on it and is carried as it drifts and turns,
//! and its body goes once nothing is near (headless: no GPU, no scripts).

use voxear_core::math::{Mat4, Vec3};
use voxear_ecs::Entity;
use voxear_engine::{
    Content, Engine,
    physics::{CharacterController, PhysicsScene},
    scene_file,
};
use voxear_render::{VoxelRocks, VoxelVolume};
use voxear_scene::{Name, Transform};

/// Level ground of the volume's own 4 m over its floor, and rocks 10 m across hanging with their middles 30 m over
/// it, one in each 64 m square, drifting further and turning faster than usual so a few seconds show it.
const SCENE: &str = "format = 1\n\n[[obj]]\nid = 1\nname = \"Ground\"\nposition = [0.0, -40.0, 0.0]\n[obj.voxel_volume]\nsize = [16.0, 64.0, 16.0]\n\
                     endless = true\nreach = 32.0\n[obj.voxel_volume.ground]\nheight = 4.0\nhills = 0.0\ngrass = 0.0\n\
                     flowers = 0.0\n[obj.voxel_volume.rocks]\nspacing = 64.0\nhow_often = 1.0\nsize = [40.0, 40.0]\n\
                     height = [60.0, 60.0]\ndrift = 6.0\nturn = 1.5\n\n[[obj]]\nid = 2\nname = \"Walker\"\n\
                     position = [0.0, 80.0, 0.0]\n[obj.character]\n";

const FRAME: f32 = 1.0 / 60.0;

fn find(engine: &Engine, name: &str) -> Entity {
    engine.world.query_ref::<(Entity, &Name)>().into_iter().find(|(_, n)| n.0 == name).unwrap().0
}

fn world_of(engine: &Engine, entity: Entity) -> Mat4 {
    voxear_scene::world_matrix(&engine.world, entity)
}

/// Moves the walker a frame, falling unless it stands, and ticks the engine.
fn walk(engine: &mut Engine, walker: Entity, falling: &mut f32) {
    let world = &mut engine.world;
    if let Some(mut physics) = world.remove_resource::<PhysicsScene>() {
        let state = physics.move_character(world, walker, Vec3::new(0.0, *falling, 0.0), FRAME);
        let standing = state.is_some_and(|state| state.ground == voxear_physics::Ground::Ground);
        *falling = if standing { 0.0 } else { *falling - 9.8 * FRAME };
        world.insert_resource(physics);
    }
    engine.tick(FRAME);
}

#[test]
fn a_walker_stands_on_a_floating_rock_and_is_carried_as_it_drifts_and_turns() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("Rocks.scene"), SCENE).unwrap();
    let mut content = Content::open(dir.path()).unwrap();
    let scene = scene_file::read(&dir.path().join("Rocks.scene")).unwrap();
    let mut engine = Engine::new();
    scene_file::spawn(&mut engine, &mut content, None, &scene, &Default::default()).unwrap();
    let (ground, walker) = (find(&engine, "Ground"), find(&engine, "Walker"));
    let rocks: VoxelRocks = engine.world.get::<VoxelVolume>(ground).unwrap().rocks.expect("rocks");
    // The rock nearest the world's middle, and the walker held high over it while its body is made.
    let rock = voxear_render::rocks_near(&rocks, [0.0, 0.0], 64.0)
        .into_iter()
        .min_by(|a, b| (a.at[0].hypot(a.at[1])).total_cmp(&b.at[0].hypot(b.at[1])))
        .expect("a rock near the middle");
    let over = Vec3::new(rock.at[0], 80.0, rock.at[1]);
    engine.world.get_mut::<Transform>(walker).unwrap().position = over;
    let started = std::time::Instant::now();
    // The slowest frame while its body is made and taken into physics: the making is on a thread of its own.
    let mut slowest = std::time::Duration::ZERO;
    let mut tick = |engine: &mut Engine| {
        let ticked = std::time::Instant::now();
        engine.tick(FRAME);
        slowest = slowest.max(ticked.elapsed());
    };
    while voxear_engine::voxel_rocks::bodies(&engine.world).is_empty() {
        assert!(started.elapsed().as_secs() < 30, "the rock's body is made within 30 s");
        engine.world.get_mut::<Transform>(walker).unwrap().position = over;
        tick(&mut engine);
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    tick(&mut engine);
    tick(&mut engine);
    eprintln!("the rock's body made in {:?}; the slowest frame {slowest:?}", started.elapsed());
    // About 5 ms on a desktop: no ground is made solid round a rock, and its boxes are made on a thread.
    assert!(slowest.as_millis() < 100, "taking a rock's body into physics holds a frame up: {slowest:?}");
    let body = voxear_engine::voxel_rocks::bodies(&engine.world)[0];

    // A ray down from over where it has drifted to meets the rock's top, high over the ground.
    let extent = voxear_render::rock_extent(&rock);
    let middle = world_of(&engine, body).transform_point3(extent * Vec3::new(0.5, 0.7, 0.5));
    let over = Vec3::new(middle.x, 80.0, middle.z);
    let hit = engine.physics().unwrap().raycast(over + Vec3::Y * 40.0, -Vec3::Y, 200.0, u32::MAX, false);
    let hit = hit.expect("the ray meets the rock");
    assert_eq!(hit.obj, body, "it meets the rock's body");
    assert!(
        hit.point.y > -36.0 + 30.0 && hit.point.y < -36.0 + 110.0,
        "its top hangs well over the ground: {}",
        hit.point.y
    );

    // Dropped on it, the walker stands on it.
    engine.world.get_mut::<Transform>(walker).unwrap().position = hit.point + Vec3::Y * 1.0;
    let mut falling = 0.0;
    for _ in 0..90 {
        walk(&mut engine, walker, &mut falling);
    }
    let on_rock =
        |engine: &Engine| world_of(engine, body).inverse().transform_point3(world_of(engine, walker).w_axis.truncate());
    let (first, rock_first) = (on_rock(&engine), world_of(&engine, body));
    let feet = world_of(&engine, walker).w_axis.truncate();
    assert!(feet.y > -36.0 + 30.0, "it stands on the rock, not the ground: {feet}");

    // Five seconds on, the rock has drifted and turned, and the walker with it: where it stands on the rock is the
    // same, though where it stands in the world is not.
    for frame in 0..300 {
        walk(&mut engine, walker, &mut falling);
        if frame == 60 {
            // A second on, it has not moved on the rock at all.
            let slid = on_rock(&engine).distance(first);
            assert!(slid < 0.05, "it rides the rock: slid {slid} m in a second");
        }
    }
    let moved = (world_of(&engine, body).w_axis - rock_first.w_axis).truncate().length();
    let turned = voxear_core::math::Quat::from_mat4(&world_of(&engine, body))
        .angle_between(voxear_core::math::Quat::from_mat4(&rock_first));
    let slid = on_rock(&engine).distance(first);
    let feet_now = world_of(&engine, walker).w_axis.truncate();
    assert!(moved > 0.5 || turned > 0.05, "the rock drifts and turns: {moved} m, {turned} rad");
    assert!(feet_now.distance(feet) > 0.3, "the walker went with it: {feet} to {feet_now}");
    // Left standing on a facet as the rock leans, it creeps a little down it: far less than the rock went, as it
    // would have gone had it not been carried.
    assert!(
        slid < moved * 0.25 + 0.1,
        "it stays where it stood on the rock: slid {slid} m while the rock moved {moved} m, turned {turned} rad"
    );
    assert!(feet_now.y > -36.0 + 30.0, "still on the rock: {feet_now}");

    // Taken far away, the walker leaves the rock's body to go after a while.
    let far = Vec3::new(rock.at[0] + 5000.0, 80.0, rock.at[1]);
    for _ in 0..(60 * 7) {
        engine.world.get_mut::<Transform>(walker).unwrap().position = far;
        engine.tick(FRAME);
    }
    assert!(engine.world.get::<CharacterController>(walker).is_some());
    assert!(!voxear_engine::voxel_rocks::bodies(&engine.world).contains(&body), "the far rock's body is let go");
}
