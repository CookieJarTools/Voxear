//! Camera Rigs: a level's camera keeps its two players framed as they move
//! apart while playing, stays put while editing, shakes, and is saved with
//! its targets by their place in the file (headless: no GPU, no scripts).

use voxear_core::math::{Quat, Vec3};
use voxear_ecs::Entity;
use voxear_engine::{
    Engine, Game, Project,
    camera_rigs::{self, CameraRig},
    lod_groups::FileRef,
    scene_file,
};
use voxear_scene::{Name, Transform};

const FRAME: f32 = 1.0 / 60.0;

const SCENE: &str = r#"format = 1

[[obj]]
id = 1
name = "Main Camera"
position = [0.0, 0.0, -10.0]
camera = { fov = 60.0 }

[obj.camera_rig]
targets = [2, 3]
side_view = true
margin = [1.0, 1.0]
dead_zone = [0.0, 0.0]
follow_damping = 0.0
zoom_damping = 0.0

[[obj]]
id = 2
name = "Player One"
position = [-3.0, 0.0, 0.0]

[[obj]]
id = 3
name = "Player Two"
position = [3.0, 2.0, 0.0]
"#;

fn game() -> (tempfile::TempDir, Game) {
    let dir = tempfile::tempdir().unwrap();
    let files = [
        ("voxear.toml", "[project]\nname = \"Rigs\"\nstart_level = \"Levels/Main.level\"\n"),
        ("Levels/Main.level", "format = 1\n[[scene]]\nscene = \"Scenes/Main.scene\"\n"),
        ("Scenes/Main.scene", SCENE),
    ];
    for (path, text) in files {
        let path = dir.path().join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    let mut game = Game::new(Project::open(dir.path()).unwrap(), Engine::new()).unwrap();
    game.start(None).unwrap();
    camera_rigs::set_view_aspect(&mut game.engine.world, 16.0, 9.0);
    (dir, game)
}

fn named(game: &Game, name: &str) -> Entity {
    game.engine.world.query_ref::<(Entity, &Name)>().into_iter().find(|(_, n)| n.0 == name).unwrap().0
}

fn pose(game: &Game, entity: Entity) -> Transform {
    *game.engine.world.get::<Transform>(entity).unwrap()
}

#[test]
fn a_rig_from_a_scene_frames_both_players_and_pulls_back_as_they_part() {
    let (_dir, mut game) = game();
    let (camera, two) = (named(&game, "Main Camera"), named(&game, "Player Two"));
    assert_eq!(game.engine.world.get::<CameraRig>(camera).unwrap().targets, [named(&game, "Player One"), two]);
    game.tick(FRAME, None);
    let at = pose(&game, camera);
    assert_eq!(at.rotation, Quat::IDENTITY, "side on");
    assert!((at.position.x, at.position.y) == (0.0, 1.0), "between them: {:?}", at.position);
    // 6 m across and a metre each side: 4 m across on a 16:9 picture is less than the nearest zoom.
    assert_eq!(camera_rigs::size_of(&game.engine.world, camera), Some(4.0));
    let near = at.position.z;

    game.engine.world.get_mut::<Transform>(two).unwrap().position = Vec3::new(27.0, 2.0, 0.0);
    game.tick(FRAME, None);
    let at = pose(&game, camera);
    assert!((at.position.x - 12.0).abs() < 1e-4, "between them: {:?}", at.position);
    // 30 m across with the margin is 32: 16 each side over 16:9 is 9 m up from the middle.
    let size = camera_rigs::size_of(&game.engine.world, camera).unwrap();
    assert!((size - 9.0).abs() < 1e-3, "{size}");
    assert!(at.position.z < near - 5.0, "pulled back: {} from {near}", at.position.z);

    // A shake jolts it, and it comes back where the players have it.
    assert_eq!(camera_rigs::shake_all(&mut game.engine.world, 0.5, 0.5), 1);
    game.tick(FRAME, None);
    assert!(pose(&game, camera).position.distance(at.position) > 1e-3);
    for _ in 0..40 {
        game.tick(FRAME, None);
    }
    assert!(pose(&game, camera).position.distance(at.position) < 1e-4);
}

#[test]
fn while_editing_the_camera_stays_where_it_was_put() {
    let (_dir, mut game) = game();
    game.engine.set_edit_mode(true);
    let camera = named(&game, "Main Camera");
    let before = pose(&game, camera);
    game.tick(FRAME, None);
    assert_eq!(pose(&game, camera).position, before.position);
}

#[test]
fn a_saved_rig_keeps_its_targets_by_their_place_in_the_file() {
    let (_dir, mut game) = game();
    let objs = ["Main Camera", "Player One", "Player Two"].map(|name| named(&game, name));
    let saved = scene_file::capture(&game.engine.world, &mut game.content, &objs);
    let text = toml::to_string(&saved).unwrap();
    let read = scene_file::parse(&text, "saved").unwrap();
    let id = |name: &str| read.objs.iter().find(|obj| obj.name == name).unwrap().id;
    let rig = read.objs.iter().find_map(|obj| obj.camera_rig.clone()).expect("the rig saved");
    assert_eq!(rig.targets, [FileRef::Id(id("Player One")), FileRef::Id(id("Player Two"))]);
    assert!(rig.side_view && rig.follow_damping == 0.0 && rig.margin == [1.0, 1.0]);
}
