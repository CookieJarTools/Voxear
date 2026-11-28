//! Each dimension keeps a middle of its own under a floating origin: the
//! world's middle moving with a viewer in the level leaves another
//! dimension's Objs at their own coordinates, so an Obj moved into it at a
//! place of its file lands beside what stands there; seen from that
//! dimension, the world's middle is its own, and a move there leaves the
//! level as it was (headless: no GPU, no scripts).

use voxear_core::math::{I64Vec3, IVec3, Vec3};
use voxear_ecs::Entity;
use voxear_engine::{Engine, Game, Project, dimensions::DimensionId};
use voxear_scene::{Name, Transform, WorldOrigin};

const FRAME: f32 = 1.0 / 60.0;

fn game() -> (tempfile::TempDir, Game) {
    let dir = tempfile::tempdir().unwrap();
    let level = "format = 1\n\n[[obj]]\nid = 1\nname = \"Eye\"\nposition = [0.0, 2.0, 0.0]\n[obj.camera]\n\n\
                 [[obj]]\nid = 2\nname = \"Here\"\nposition = [2100.0, 0.0, 0.0]\n\n\
                 [[obj]]\nid = 3\nname = \"Traveller\"\nposition = [2000.0, 0.0, 0.0]\n";
    let far = "format = 1\n\n[dimension]\nkind = \"overworld\"\n\n[[obj]]\nid = 1\nname = \"There\"\nposition = [5.0, 1.0, 5.0]\n";
    let files = [
        ("voxear.toml", "[project]\nname = \"Far\"\nstart_level = \"Levels/Main.level\"\n".to_string()),
        ("Levels/Main.level", "format = 1\n[[scene]]\nscene = \"Scenes/Main.scene\"\n".to_string()),
        ("Scenes/Main.scene", level.to_string()),
        ("Dimensions/Far.dimension", far.to_string()),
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

fn at(game: &Game, entity: Entity) -> Vec3 {
    game.engine.world.get::<Transform>(entity).unwrap().position
}

#[test]
fn another_dimension_keeps_its_own_coordinates_while_the_levels_middle_moves() {
    let (_dir, mut game) = game();
    let guid = game.content.db().guid_of("Dimensions/Far.dimension").unwrap();
    // The level's middle moves 2 km with its viewer.
    game.engine.move_origin(IVec3::new(-2048, 0, 0));
    let (here, traveller) = (named(&game, "Here"), named(&game, "Traveller"));
    assert_eq!(at(&game, here), Vec3::new(52.0, 0.0, 0.0));
    // A dimension made now is where its file puts it, not where the level's middle has got to.
    let far = game.make_dimension(guid, 0, None).unwrap();
    let there = named(&game, "There");
    assert_eq!(at(&game, there), Vec3::new(5.0, 1.0, 5.0));
    // An Obj moved into it at a place of its file stands beside what is there.
    assert!(voxear_engine::dimension_scripts::move_to(
        &mut game.engine.world,
        traveller,
        far,
        Vec3::new(5.0, 2.0, 6.0)
    ));
    assert!(
        at(&game, traveller).distance(at(&game, there)) < 2.0,
        "{} beside {}",
        at(&game, traveller),
        at(&game, there)
    );
    // The level's middle moving again leaves the dimension's Objs where they are.
    game.engine.move_origin(IVec3::new(-1024, 0, 0));
    assert_eq!(at(&game, there), Vec3::new(5.0, 1.0, 5.0));
    assert_eq!(at(&game, traveller), Vec3::new(5.0, 2.0, 6.0));
    assert_eq!(at(&game, here), Vec3::new(-972.0, 0.0, 0.0));
    assert_eq!(WorldOrigin::of(&game.engine.world), WorldOrigin(I64Vec3::new(3072, 0, 0)));

    // The camera goes there too: the world's middle is the dimension's own, and the level keeps its own.
    let eye = named(&game, "Eye");
    assert!(voxear_engine::dimension_scripts::move_to(&mut game.engine.world, eye, far, Vec3::new(0.0, 2.0, 0.0)));
    game.tick(FRAME, None);
    assert_eq!(voxear_engine::dimensions::current(&game.engine.world), far);
    assert_eq!(WorldOrigin::of(&game.engine.world), WorldOrigin::default());
    assert_eq!(
        WorldOrigin::in_dimension(&game.engine.world, DimensionId::LEVEL),
        WorldOrigin(I64Vec3::new(3072, 0, 0))
    );
    // A move seen from there moves its Objs alone.
    game.engine.move_origin(IVec3::new(0, 0, -1024));
    assert_eq!(at(&game, there), Vec3::new(5.0, 1.0, -1019.0));
    assert_eq!(at(&game, here), Vec3::new(-972.0, 0.0, 0.0), "the level stays");
    assert_eq!(WorldOrigin::of(&game.engine.world), WorldOrigin(I64Vec3::new(0, 0, 1024)));

    // Back in the level, its middle is the world's again, and the dimension let go forgets its own.
    assert!(voxear_engine::dimension_scripts::move_to(
        &mut game.engine.world,
        eye,
        DimensionId::LEVEL,
        Vec3::new(0.0, 2.0, 0.0)
    ));
    game.tick(FRAME, None);
    assert_eq!(WorldOrigin::of(&game.engine.world), WorldOrigin(I64Vec3::new(3072, 0, 0)));
    assert!(game.let_go_dimension(far));
    assert_eq!(WorldOrigin::in_dimension(&game.engine.world, far), WorldOrigin::default());
}
