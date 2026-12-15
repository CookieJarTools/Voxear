//! Debris flying where what was built in an endless Voxel Volume breaks:
//! a blast throws chunks in the wall's colours that fall, settle on the
//! ground and shrink away, their bodies kept in a pool no larger than the
//! volume says; debris off throws none; a volume holding its pieces to the
//! play plane holds its debris there; a script's throw; and a volume taken
//! away takes its pool (headless: no GPU, no scripts).

use voxear_core::math::Vec3;
use voxear_ecs::Entity;
use voxear_engine::{
    Engine, Game, Project,
    physics::Rigidbody,
    voxel_collapse::{BlastOptions, all_settled, blast},
    voxel_debris::{EACH_STEP, VoxelDebrisBit, live, pooled, throw, waiting},
    voxel_volumes::{VoxelEditData, VoxelEditShape, set_debris, set_felling, shape_edit},
};
use voxear_render::{VoxelDebris, VoxelFelling, VoxelMaterial};
use voxear_scene::{Hidden, Name, Transform};

/// Flat ground of its own a metre up, its corner at the world's middle, a camera over it.
const SCENE: &str = "format = 1\n\n[[obj]]\nid = 1\nname = \"Ground\"\n[obj.voxel_volume]\nsize = [24.0, 32.0, 24.0]\n\
                     endless = true\nreach = 32.0\n[obj.voxel_volume.ground]\nheight = 1.0\nhills = 0.0\ngrass = 0.0\n\n\
                     [[obj]]\nid = 2\nname = \"Eye\"\nposition = [8.0, 6.0, -4.0]\n[obj.camera]\n";

fn game() -> (tempfile::TempDir, Game) {
    let dir = tempfile::tempdir().unwrap();
    let files = [
        ("voxear.toml", "[project]\nname = \"Rubble\"\nstart_level = \"Levels/Main.level\"\n".to_string()),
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
    // A wall of bricks 6 m long, 2 m high and half a metre thick, along X from 5 to 11 at Z 8.
    let wall = VoxelEditData {
        shape: VoxelEditShape::Box,
        at: [8.0, 1.0, 8.0],
        size: [6.0, 2.0, 0.5],
        fill: Some(VoxelMaterial::Bricks),
        ..VoxelEditData::default()
    };
    assert_eq!(shape_edit(&mut game.engine.world, &wall, None), 1);
    (dir, game)
}

fn ground(game: &Game) -> Entity {
    game.engine.world.query_ref::<(Entity, &Name)>().into_iter().find(|(_, n)| n.0 == "Ground").unwrap().0
}

fn tick(game: &mut Game) {
    if !all_settled(&game.engine.world) {
        std::thread::sleep(std::time::Duration::from_millis(1000 / 60));
    }
    game.tick(1.0 / 60.0, None);
}

/// Every chunk flying: where it is, and its colour.
fn flying(game: &Game) -> Vec<(Vec3, [u8; 4])> {
    game.engine
        .world
        .query_ref::<(&VoxelDebrisBit, &Transform)>()
        .into_iter()
        .filter(|(bit, _)| bit.live)
        .map(|(bit, t)| (t.position, bit.colour))
        .collect()
}

/// Ticks until the first chunks fly, a few ticks at most: the first may come before physics has stepped.
fn tick_until_thrown(game: &mut Game) {
    for _ in 0..6 {
        tick(game);
        if live(&game.engine.world) > 0 {
            return;
        }
    }
}

fn hole_in_the_wall(game: &mut Game) {
    let done = blast(&mut game.engine.world, Vec3::new(8.0, 2.0, 8.0), 0.8, BlastOptions::default(), None);
    assert!(done.dug > 500, "{done:?}");
}

#[test]
fn a_blast_throws_debris_in_the_walls_colours_that_settles_and_shrinks_away() {
    let (_dir, mut game) = game();
    let debris = VoxelDebris { lasts: 3.0, ..VoxelDebris::default() };
    assert_eq!(set_debris(&mut game.engine.world, debris, None), 1);
    hole_in_the_wall(&mut game);
    assert!(waiting(&game.engine.world) > 0, "nothing thrown");
    // Thrown a few a step, never all at once.
    tick_until_thrown(&mut game);
    let first = live(&game.engine.world);
    assert!(first > 0 && first <= EACH_STEP, "{first} thrown in the first step");
    for _ in 0..10 {
        tick(&mut game);
    }
    let thrown = flying(&game);
    eprintln!("{} chunks flying, {} pooled", thrown.len(), pooled(&game.engine.world));
    assert!(thrown.len() >= 10, "{}", thrown.len());
    assert!(pooled(&game.engine.world) <= debris.most as usize);
    // In the bricks' colours: reddish, none of them the grey of nothing built.
    let reddish = thrown.iter().filter(|(_, c)| c[0] > c[2] && c != &[160, 150, 140, 255]).count();
    assert!(reddish * 10 >= thrown.len() * 9, "{reddish} of {} in the bricks' colours", thrown.len());
    // A second and a half on they lie on the ground round the wall, still.
    for _ in 0..90 {
        tick(&mut game);
    }
    let lying = flying(&game);
    let on_ground = lying.iter().filter(|(at, _)| at.y > 0.9 && at.y < 3.2).count();
    assert!(on_ground * 10 >= lying.len() * 9, "{on_ground} of {} on the ground: {lying:?}", lying.len());
    let spread = lying.iter().map(|(at, _)| (at.x - 8.0).abs().max((at.z - 8.0).abs())).fold(0.0, f32::max);
    assert!(spread > 0.5 && spread < 12.0, "thrown {spread} m");
    // Once their time is up they are gone, hidden and without bodies, waiting in the pool.
    for _ in 0..180 {
        tick(&mut game);
    }
    assert_eq!(live(&game.engine.world), 0);
    let world = &game.engine.world;
    let resting: Vec<Entity> = world.query_ref::<(Entity, &VoxelDebrisBit)>().into_iter().map(|(e, _)| e).collect();
    assert!(!resting.is_empty());
    for entity in resting {
        assert!(world.has::<Hidden>(entity) && !world.has::<Rigidbody>(entity));
    }
}

#[test]
fn no_more_chunks_than_the_pool_holds_and_none_where_debris_is_off() {
    let (_dir, mut game) = game();
    let small = VoxelDebris { most: 10, ..VoxelDebris::default() };
    set_debris(&mut game.engine.world, small, None);
    hole_in_the_wall(&mut game);
    let mut most = 0;
    for _ in 0..30 {
        tick(&mut game);
        most = most.max(pooled(&game.engine.world));
    }
    assert!(most > 0 && most <= 10, "{most}");
    // A second blast while the pool is full throws its oldest again.
    let first: Vec<Entity> =
        game.engine.world.query_ref::<(Entity, &VoxelDebrisBit)>().into_iter().map(|(e, _)| e).collect();
    let done = blast(&mut game.engine.world, Vec3::new(6.0, 1.5, 8.0), 0.6, BlastOptions::default(), None);
    assert!(done.dug > 100);
    for _ in 0..10 {
        tick(&mut game);
    }
    let after: Vec<Entity> =
        game.engine.world.query_ref::<(Entity, &VoxelDebrisBit)>().into_iter().map(|(e, _)| e).collect();
    assert_eq!(pooled(&game.engine.world), 10);
    assert!(after.iter().all(|e| first.contains(e)), "the same ten bodies");

    let (_dir, mut game) = self::game();
    set_debris(&mut game.engine.world, VoxelDebris { on: false, ..VoxelDebris::default() }, None);
    hole_in_the_wall(&mut game);
    for _ in 0..30 {
        tick(&mut game);
    }
    assert_eq!(pooled(&game.engine.world), 0, "debris off");
}

#[test]
fn a_volume_holding_pieces_to_the_play_plane_holds_its_debris_there() {
    let (_dir, mut game) = game();
    let felling = VoxelFelling { in_plane: true, ..VoxelFelling::default() };
    set_felling(&mut game.engine.world, felling, None);
    hole_in_the_wall(&mut game);
    tick_until_thrown(&mut game);
    let started: Vec<(Entity, f32)> = game
        .engine
        .world
        .query_ref::<(Entity, &VoxelDebrisBit, &Transform)>()
        .into_iter()
        .filter(|(_, bit, _)| bit.live)
        .map(|(e, _, t)| (e, t.position.z))
        .collect();
    assert!(!started.is_empty());
    for _ in 0..60 {
        tick(&mut game);
    }
    for (entity, z) in started {
        let now = game.engine.world.get::<Transform>(entity).unwrap().position.z;
        assert!((now - z).abs() < 1.0e-3, "moved along Z from {z} to {now}");
    }
}

#[test]
fn a_script_throws_debris_and_a_volume_taken_away_takes_its_pool() {
    let (_dir, mut game) = game();
    let at = Vec3::new(14.0, 3.0, 14.0);
    let thrown = throw(&mut game.engine.world, at, Vec3::new(0.0, 3.0, 0.0), 5, Some([20, 200, 40, 255]));
    assert_eq!(thrown, 5);
    tick_until_thrown(&mut game);
    let green = flying(&game);
    assert_eq!(green.len(), 5);
    assert!(green.iter().all(|(p, c)| *c == [20, 200, 40, 255] && p.distance(at) < 1.0), "{green:?}");
    // Thrown up, they rise first.
    for _ in 0..6 {
        tick(&mut game);
    }
    assert!(flying(&game).iter().all(|(p, _)| p.y > at.y), "{:?}", flying(&game));
    // Asked for more than the pool holds, as many as it holds.
    assert_eq!(throw(&mut game.engine.world, at, Vec3::ZERO, 500, None), VoxelDebris::default().most as usize);
    let volume = ground(&game);
    game.engine.world.despawn(volume);
    tick(&mut game);
    assert_eq!(pooled(&game.engine.world), 0);
}
