//! Voxel Volumes of a set size changed as endless ones are: a floor built in
//! one from its scene that a ball lands on, a wall built and a hole carved
//! while the game plays, rays that meet them, their changes captured, reset
//! and put back, and a turned one left as it is (headless: no GPU, no
//! scripts).

use voxear_core::math::Vec3;
use voxear_ecs::Entity;
use voxear_engine::{
    Engine, Game, Project,
    physics::VoxelCollider,
    voxel_rounds::{apply, capture, reset},
    voxel_volumes::{VoxelEditData, VoxelEditShape, changeable, raycast, set_voxels, shape_edit, sync_colliders},
};
use voxear_render::{VoxelKind, VoxelMaterial, VoxelVolume};
use voxear_scene::{Name, Transform};

/// A crate 4 m a side at 8 voxels a metre, a rock floor a metre thick built in it, a ball over it; and the same
/// volume turned a little.
const SCENE: &str = "format = 1\n\n\
                     [[obj]]\nid = 1\nname = \"Crate\"\nposition = [10.0, 0.0, 0.0]\n[obj.voxel_volume]\n\
                     size = [4.0, 4.0, 4.0]\nvoxels_per_metre = 8\nground_on = false\n\
                     [[obj.voxel_volume.edits]]\nshape = \"box\"\nat = [2.0, 0.0, 2.0]\nsize = [4.0, 1.0, 4.0]\n\
                     fill = \"rock\"\n\n\
                     [[obj]]\nid = 2\nname = \"Turned\"\nposition = [30.0, 0.0, 0.0]\nrotation = [0.0, 30.0, 0.0]\n\
                     [obj.voxel_volume]\nsize = [4.0, 4.0, 4.0]\nvoxels_per_metre = 8\nground_on = false\n\n\
                     [[obj]]\nid = 3\nname = \"Ball\"\nposition = [12.0, 3.0, 2.0]\n\
                     [obj.collider]\nshape = \"sphere\"\nradius = 0.5\n[obj.rigidbody]\n\n\
                     [[obj]]\nid = 4\nname = \"Eye\"\nposition = [12.0, 3.0, -8.0]\n[obj.camera]\n";

fn game() -> (tempfile::TempDir, Game) {
    let dir = tempfile::tempdir().unwrap();
    let files = [
        ("voxear.toml", "[project]\nname = \"Crate\"\nstart_level = \"Levels/Main.level\"\n".to_string()),
        ("Levels/Main.level", "format = 1\n[[scene]]\nscene = \"Scenes/Crate.scene\"\n".to_string()),
        ("Scenes/Crate.scene", SCENE.to_string()),
    ];
    for (path, text) in files {
        let path = dir.path().join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    let mut game = Game::new(Project::open(dir.path()).unwrap(), Engine::new()).unwrap();
    game.start(None).unwrap();
    (dir, game)
}

fn named(game: &Game, name: &str) -> Entity {
    game.engine.world.query_ref::<(Entity, &Name)>().into_iter().find(|(_, n)| n.0 == name).unwrap().0
}

fn play(game: &mut Game, seconds: f32) {
    let mut time = 0.0;
    while time < seconds {
        game.tick(1.0 / 60.0, None);
        time += 1.0 / 60.0;
    }
}

/// Gives the collider time to be made again after a change, on its own thread.
fn settle_collision(game: &mut Game) {
    for _ in 0..200 {
        sync_colliders(&mut game.engine.world);
        let crate_ = named(game, "Crate");
        let world = &game.engine.world;
        let volume = world.get::<VoxelVolume>(crate_).unwrap();
        let collider = world.get::<VoxelCollider>(crate_).unwrap();
        if voxear_render::VoxelFixedSolids::of(volume).is_some_and(|now| {
            let mut a = vec![false; 32 * 32 * 32];
            let mut b = vec![false; 32 * 32 * 32];
            now.fill([0; 3], [32; 3], &mut a);
            collider.0.fill([0; 3], [32; 3], &mut b);
            a == b
        }) {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    panic!("the collider was not made again");
}

fn boxed(at: [f32; 3], size: [f32; 3], fill: Option<VoxelMaterial>) -> VoxelEditData {
    VoxelEditData { shape: VoxelEditShape::Box, at, size, fill, ..VoxelEditData::default() }
}

#[test]
fn a_volume_of_a_set_size_is_built_in_from_its_scene_and_while_playing_and_collides_where_it_was_built() {
    let (_dir, mut game) = game();
    let (crate_, turned, ball) = (named(&game, "Crate"), named(&game, "Turned"), named(&game, "Ball"));
    assert!(changeable(&game.engine.world, crate_));
    assert!(!changeable(&game.engine.world, turned), "a turned one is left as it is");
    // The ball lands on the floor its scene built, a metre up.
    play(&mut game, 2.0);
    let y = game.engine.world.get::<Transform>(ball).unwrap().position.y;
    assert!((y - 1.5).abs() < 0.05, "the ball rests on the floor: {y}");
    // A ray from over it meets the floor; one past the crate's side meets nothing.
    let world = &game.engine.world;
    let (hit_volume, hit) = raycast(world, Vec3::new(11.0, 3.0, 1.0), Vec3::NEG_Y, 10.0, None).unwrap();
    assert_eq!(hit_volume, crate_);
    assert!((hit.point.y - 1.0).abs() < 1e-3 && hit.normal == Vec3::Y, "{hit:?}");
    assert!(raycast(world, Vec3::new(9.5, 3.0, 1.0), Vec3::NEG_Y, 10.0, None).is_none(), "beside the crate");
    // While playing: a wall of bricks built on the floor, in world space, and a hole carved under the ball.
    let world = &mut game.engine.world;
    assert_eq!(shape_edit(world, &boxed([10.5, 1.0, 2.0], [0.5, 2.0, 4.0], Some(VoxelMaterial::Bricks)), None), 1);
    assert_eq!(shape_edit(world, &boxed([30.0, 1.0, 2.0], [0.5, 2.0, 4.0], Some(VoxelMaterial::Bricks)), None), 0);
    let wall = raycast(world, Vec3::new(13.0, 2.0, 2.0), Vec3::NEG_X, 10.0, None).map(|(_, hit)| hit.point.x);
    assert!(wall.is_some_and(|x| (x - 10.75).abs() < 1e-3), "the wall is met at once: {wall:?}");
    shape_edit(world, &boxed([12.0, 0.5, 2.0], [1.5, 0.5, 1.5], None), Some(crate_));
    settle_collision(&mut game);
    play(&mut game, 2.0);
    let y = game.engine.world.get::<Transform>(ball).unwrap().position.y;
    assert!((y - 1.0).abs() < 0.05, "the ball dropped into the hole carved half a metre deep: {y}");
    // Voxels placed and dug one at a time.
    let world = &mut game.engine.world;
    let bricks = VoxelKind { material: VoxelMaterial::Bricks, tint: None, anchored: false };
    assert_eq!(set_voxels(world, &[Vec3::new(13.5, 3.5, 3.5), Vec3::new(14.5, 3.5, 3.5)], Some(bricks), None), 1);
    let placed = raycast(world, Vec3::new(13.56, 6.0, 3.56), Vec3::NEG_Y, 10.0, None).map(|(_, hit)| hit.point.y);
    assert!(placed.is_some_and(|y| (y - 3.625).abs() < 1e-3), "{placed:?}");
}

#[test]
fn a_volume_of_a_set_size_has_its_changes_captured_reset_and_put_back() {
    let (_dir, mut game) = game();
    let (crate_, turned) = (named(&game, "Crate"), named(&game, "Turned"));
    let world = &mut game.engine.world;
    shape_edit(world, &boxed([12.0, 1.0, 2.0], [1.0, 1.0, 1.0], Some(VoxelMaterial::Planks)), Some(crate_));
    let dirt = VoxelKind { material: VoxelMaterial::Dirt, tint: None, anchored: false };
    set_voxels(world, &[Vec3::new(10.1, 3.9, 0.1)], Some(dirt), Some(crate_));
    let changed = world.get::<VoxelVolume>(crate_).unwrap().clone();
    let bytes = capture(world, crate_).unwrap();
    assert!(reset(world, crate_));
    let as_made = world.get::<VoxelVolume>(crate_).unwrap();
    assert_eq!((as_made.edits.len(), as_made.changes.count()), (1, 0), "back to its scene's floor");
    assert!(apply(world, crate_, &bytes).unwrap());
    let back = world.get::<VoxelVolume>(crate_).unwrap();
    assert_eq!(back.edits, changed.edits);
    assert_eq!(back.changes.count(), 1);
    assert!(capture(world, turned).is_none(), "a turned one takes no changes");
}
