//! Bodies hitting what was built in an endless Voxel Volume crush and
//! break it: a car rammed into a stone wall dents it, then breaks through
//! after a few hard rams, the wall over the breach standing; a soft hit
//! raises dust and nothing more; a heavy car going fast breaks through at
//! once (headless: no GPU, no scripts).

use voxear_core::math::{Quat, Vec3};
use voxear_ecs::Entity;
use voxear_engine::{
    Engine, Game, Project,
    physics::{Collider, PhysicsScene, Rigidbody, Vehicle, Wheel},
    voxel_collapse::all_settled,
    voxel_felling::{PieceFall, VoxelPieceBody},
    voxel_impacts::{VoxelImpact, impacts},
    voxel_volumes::{VoxelEditData, VoxelEditShape, shape_edit},
};
use voxear_render::{VoxelMaterial, VoxelSolids, VoxelVolume};
use voxear_scene::{Name, Parent, Transform};

/// Flat ground of its own a metre up, its corner at the world's middle, a camera over it.
const SCENE: &str = "format = 1\n\n[[obj]]\nid = 1\nname = \"Ground\"\n[obj.voxel_volume]\nsize = [48.0, 32.0, 48.0]\n\
                     endless = true\nreach = 32.0\n[obj.voxel_volume.ground]\nheight = 1.0\nhills = 0.0\ngrass = 0.0\n\n\
                     [[obj]]\nid = 2\nname = \"Eye\"\nposition = [17.0, 6.0, 8.0]\n[obj.camera]\n";

/// The wall's face toward the car, along Z, and how thick it is.
const FACE: f32 = 20.0;
const THICK: f32 = 0.5;

fn game() -> (tempfile::TempDir, Game) {
    let dir = tempfile::tempdir().unwrap();
    let files = [
        ("voxear.toml", "[project]\nname = \"Ram\"\nstart_level = \"Levels/Main.level\"\n".to_string()),
        ("Levels/Main.level", "format = 1\n[[scene]]\nscene = \"Scenes/Wall.scene\"\n".to_string()),
        ("Scenes/Wall.scene", SCENE.to_string()),
    ];
    for (path, text) in files {
        let path = dir.path().join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    let mut game = Game::new(Project::open(dir.path()).unwrap(), Engine::new()).unwrap();
    game.start(None).unwrap();
    // A wall of ashlar 26 m long, 4 m high and half a metre thick, from X 4 to 30.
    let wall = VoxelEditData {
        shape: VoxelEditShape::Box,
        at: [17.0, 1.0, FACE + THICK * 0.5],
        size: [26.0, 4.0, THICK],
        fill: Some(VoxelMaterial::Ashlar),
        ..VoxelEditData::default()
    };
    assert_eq!(shape_edit(&mut game.engine.world, &wall, None), 1);
    (dir, game)
}

fn ground(game: &Game) -> Entity {
    game.engine.world.query_ref::<(Entity, &Name)>().into_iter().find(|(_, n)| n.0 == "Ground").unwrap().0
}

fn volume(game: &Game) -> VoxelVolume {
    game.engine.world.get::<VoxelVolume>(ground(game)).unwrap().clone()
}

/// A car of `mass` kg on four wheels, its body 1.8 m wide, 0.6 m high and 4 m long, facing +Z.
fn car(game: &mut Game, mass: f32, x: f32) -> Entity {
    let world = &mut game.engine.world;
    let car = world.spawn((Transform::from_position(Vec3::new(x, 1.8, 0.0)), Name("Car".into())));
    world.insert(car, Collider { size: [1.8, 0.6, 4.0], ..Collider::default() });
    world.insert(car, Rigidbody { mass, ..Rigidbody::default() });
    world.insert(car, Vehicle::default());
    for (x, z) in [(-0.9, 1.4), (0.9, 1.4), (-0.9, -1.4), (0.9, -1.4)] {
        let wheel = world.spawn((Transform::from_position(Vec3::new(x, -0.4, z)), Parent(car)));
        world.insert(
            wheel,
            Wheel { steer_angle: if z > 0.0 { 35.0 } else { 0.0 }, powered: z < 0.0, ..Wheel::default() },
        );
    }
    car
}

/// Ticks once; while the volume's thread works out what gives way, the clock is let catch up.
fn tick(game: &mut Game) {
    if !all_settled(&game.engine.world) {
        std::thread::sleep(std::time::Duration::from_millis(1000 / 60));
    }
    game.tick(1.0 / 60.0, None);
}

fn play(game: &mut Game, seconds: f32) {
    for _ in 0..(seconds * 60.0) as usize {
        tick(game);
    }
}

/// Plays until nothing built falls and the volume has settled, `most` seconds at most.
fn play_until_settled(game: &mut Game, most: f32) {
    let mut time = 0.0;
    while time < most {
        tick(game);
        time += 1.0 / 60.0;
        let live = game
            .engine
            .world
            .query_ref::<&VoxelPieceBody>()
            .into_iter()
            .filter(|body| body.built && body.fall != PieceFall::Resting)
            .count();
        if live == 0 && all_settled(&game.engine.world) && time > 0.5 {
            break;
        }
    }
}

fn velocity(game: &mut Game, car: Entity) -> Vec3 {
    let physics = game.engine.world.resource::<PhysicsScene>().unwrap();
    physics.world().velocity(physics.body(car).unwrap()).0
}

/// Puts the car `back` metres from the wall's face, at rest, then sends it at the wall at `speed`; plays until it hit
/// and what it broke has settled: what each hit did, and the volume as it was the moment it broke through, before what
/// fell from over the breach lands in it.
fn ram(game: &mut Game, car: Entity, x: f32, back: f32, speed: f32) -> (Vec<VoxelImpact>, Option<VoxelVolume>) {
    {
        let place = game.engine.world.get_mut::<Transform>(car).unwrap();
        (place.position, place.rotation) = (Vec3::new(x, 1.8, FACE - 2.0 - back), Quat::IDENTITY);
    }
    // Once the wall's collision round it is made, and the car has come to rest on its wheels.
    let wall = ground(game);
    let mut still = 0;
    for _ in 0..600 {
        tick(game);
        let physics = game.engine.world.resource::<PhysicsScene>().unwrap();
        let made = physics.voxels_made(wall, Vec3::new(x - 3.0, 1.0, FACE - 1.0), Vec3::new(x + 3.0, 3.0, FACE + 1.0));
        let id = physics.body(car).unwrap();
        let (going, turning) = physics.world().velocity(id);
        still = if going.length() < 0.05 && turning.length() < 0.05 { still + 1 } else { 0 };
        if made && still >= 30 {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    let mut physics = game.engine.world.remove_resource::<PhysicsScene>().unwrap();
    let id = physics.body(car).unwrap();
    // Square to the wall where it was put, at the height it rests at on its wheels.
    let at = Vec3::new(x, physics.world().transform(id).0.y, FACE - 2.0 - back);
    physics.world_mut().set_transform(id, at, Quat::IDENTITY);
    physics.world_mut().set_active(id, true);
    physics.world_mut().set_velocity(id, Vec3::new(0.0, 0.0, speed), Vec3::ZERO);
    game.engine.world.insert_resource(physics);
    let mut hits = Vec::new();
    let mut breached = None;
    let mut since_hit = None;
    for _ in 0..240 {
        tick(game);
        for hit in impacts(&game.engine.world) {
            if !hits.contains(&hit) {
                hits.push(hit);
                since_hit = Some(0);
            }
        }
        // For a second after a hit, as fast as a game plays: what it broke is worked out, and the collision round it
        // made again, on threads of their own as the game goes on.
        if let Some(ticks) = since_hit.filter(|ticks| *ticks < 60) {
            std::thread::sleep(std::time::Duration::from_millis(1000 / 60));
            since_hit = Some(ticks + 1);
        }
        if breached.is_none() && hits.iter().any(|hit| hit.through) {
            breached = Some(volume(game));
        }
    }
    play_until_settled(game, 20.0);
    (hits, breached)
}

/// How deep the wall is crushed at the middle of where the car hits it, at X `x`, in metres: how far in from its face
/// its first solid voxel is, 0.8 m over the ground; the whole wall where it is gone through there.
fn dent(volume: &VoxelVolume, x: f32) -> f32 {
    let solids = VoxelSolids::of(volume).unwrap();
    let low = [(x * 16.0) as i32, (1.8 * 16.0) as i32, (FACE * 16.0) as i32];
    let mut solid = vec![false; 8];
    solids.fill(low, [1, 1, 8], &mut solid);
    solid.iter().position(|s| *s).map_or(THICK, |first| first as f32 / 16.0)
}

/// How many voxels of the wall between X `from` and `to` and heights `low` and `high` over its foot are solid, and of
/// how many.
fn wall_in(volume: &VoxelVolume, from: f32, to: f32, low: f32, high: f32) -> (usize, usize) {
    let solids = VoxelSolids::of(volume).unwrap();
    let least = [(from * 16.0) as i32, ((1.0 + low) * 16.0) as i32, (FACE * 16.0) as i32];
    let size = [((to - from) * 16.0) as i32, ((high - low) * 16.0) as i32, (THICK * 16.0) as i32];
    let mut solid = vec![false; (size[0] * size[1] * size[2]) as usize];
    solids.fill(least, size, &mut solid);
    (solid.iter().filter(|s| **s).count(), solid.len())
}

#[test]
fn a_car_rammed_into_a_wall_dents_it_then_breaks_through_and_the_wall_over_the_breach_stands() {
    let (_dir, mut game) = game();
    let car = car(&mut game, 1250.0, 17.0);
    play(&mut game, 1.0);
    let whole = wall_in(&volume(&game), 4.0, 30.0, 0.0, 4.0);
    assert_eq!(whole.0, whole.1, "the wall stands whole");
    let mut dents = Vec::new();
    let mut broke = None;
    for k in 0..4 {
        let (hits, breached) = ram(&mut game, car, 17.0, 1.0, 14.0);
        let after = volume(&game);
        let depth = dent(&after, 17.0);
        eprintln!("ram {}: {hits:?}, crushed {depth:.3} m deep", k + 1);
        assert!(!hits.is_empty(), "ram {} hit the wall", k + 1);
        if hits.iter().any(|hit| hit.through) {
            broke = Some((k + 1, hits.iter().find(|hit| hit.through).copied().unwrap(), breached.unwrap()));
            break;
        }
        dents.push(depth);
        let hit = hits[0];
        assert!(hit.crushed > 0, "ram {} dents the wall: {hit:?}", k + 1);
    }
    // Dents first, a few centimetres to a hand deep each, deeper each time.
    assert!(dents[0] >= 0.03 && dents[0] <= 0.16, "{dents:?}");
    assert!(dents.windows(2).all(|d| d[1] >= d[0]), "{dents:?}");
    let (rams, hit, breached) = broke.expect("broke through");
    assert_eq!(rams, 4, "broke through on the fourth ram: {dents:?}");
    // The car went on through, slowed.
    assert!(hit.kept > 0.5 && hit.kept < hit.speed * 0.9, "{hit:?}");
    let after = volume(&game);
    // A breach the size of the bumper, ragged: gone where it hit, the wall either side standing.
    let breach = wall_in(&breached, 16.2, 17.8, 0.5, 1.0);
    let beside = [wall_in(&after, 13.0, 14.5, 0.0, 1.5), wall_in(&after, 19.5, 21.0, 0.0, 1.5)];
    eprintln!("breach {breach:?}, beside {beside:?}");
    assert!(breach.0 * 4 < breach.1, "gone through where it hit: {breach:?}");
    for (solid, of) in beside {
        assert!(solid * 10 >= of * 9, "the wall beside the breach stands: {solid} of {of}");
    }
    // The wall over the breach bears its own weight, and stands.
    let over = wall_in(&after, 16.0, 18.0, 2.5, 4.0);
    assert!(
        over.0 * 10 >= over.1 * 8,
        "the wall over the breach stands, a ragged piece of it fallen at most: {over:?}"
    );
}

#[test]
fn a_soft_hit_raises_dust_and_nothing_more() {
    let (_dir, mut game) = game();
    let car = car(&mut game, 1250.0, 17.0);
    play(&mut game, 1.0);
    let before = volume(&game);
    let (hits, _) = ram(&mut game, car, 17.0, 1.0, 5.0);
    eprintln!("{hits:?}");
    assert!(!hits.is_empty(), "it hit");
    assert!(hits.iter().all(|hit| hit.crushed == 0 && hit.loosened == 0 && !hit.through), "{hits:?}");
    assert_eq!(volume(&game).changes, before.changes, "nothing crushed");
}

#[test]
fn a_heavy_car_going_fast_breaks_through_at_once_and_the_wall_over_a_wide_breach_by_a_corner_gives_way() {
    let (_dir, mut game) = game();
    let car = car(&mut game, 1900.0, 6.0);
    // Swept as it moves: going half a metre a step, it would pass through the wall between steps.
    game.engine.world.get_mut::<Rigidbody>(car).unwrap().continuous = true;
    play(&mut game, 1.0);
    let (hits, breached) = ram(&mut game, car, 6.0, 3.0, 28.0);
    eprintln!("{hits:?}");
    let hit = hits.iter().find(|hit| hit.through).copied().expect("broke through in one hit");
    assert!(hit.kept > 1.0 && hit.kept < hit.speed * 0.9, "{hit:?}");
    let after = volume(&game);
    let breach = wall_in(&breached.unwrap(), 5.2, 6.8, 0.5, 1.0);
    assert!(breach.0 * 4 < breach.1, "{breach:?}");
    // Wider than the bumper, and the wall over it near the corner came down with it.
    let over = wall_in(&after, 4.0, 8.0, 1.5, 4.0);
    eprintln!("breach {breach:?}, over it {over:?}");
    assert!(over.0 * 10 < over.1 * 9, "the wall over the breach by the corner gave way: {over:?}");
    // The rest of the wall stands.
    let far = wall_in(&after, 14.0, 30.0, 0.0, 4.0);
    assert!(far.0 * 20 >= far.1 * 19, "{far:?}");
}

#[test]
fn a_body_that_breaks_nothing_never_crushes() {
    let (_dir, mut game) = game();
    let car = car(&mut game, 1250.0, 17.0);
    game.engine.world.get_mut::<Rigidbody>(car).unwrap().breaks = 0.0;
    play(&mut game, 1.0);
    let before = volume(&game);
    let (hits, _) = ram(&mut game, car, 17.0, 1.0, 14.0);
    assert!(hits.is_empty(), "{hits:?}");
    assert_eq!(volume(&game).changes, before.changes);
    let _ = velocity(&mut game, car);
}
