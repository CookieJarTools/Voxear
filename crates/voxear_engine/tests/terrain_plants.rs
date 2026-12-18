//! Plants a heightmap Terrain grows by rule: a Foliage under a Terrain
//! scatters its plants on the surfaces it names, round the camera, a tile at
//! a time, standing on the ground, the same every run.

use voxear_ecs::Entity;
use voxear_engine::{Engine, Game, Project, terrain_plants};
use voxear_scene::{EditorOnly, Name, Plant, Transform};
use voxear_terrain::{
    file::TerrainFile,
    layers::{Layer, LayerKind, Mask},
    noise::NoiseStyle,
    surfaces::{Cover, Surface},
};

/// Hills 1024 m across, two tiles by two, of grass with rock where they are
/// steep; trees on the grass; a camera over (100, 100).
fn project() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let noise = LayerKind::Noise { style: NoiseStyle::Fractal, scale: 120.0, height: 60.0, octaves: 4, seed: 3 };
    let mut rock = Surface::new(Some("Materials/Rock.material".into()));
    rock.cover = Cover::Rules;
    rock.mask = Mask { slope: Some([18.0, 90.0]), ..Mask::default() };
    let file = TerrainFile {
        size: 1024.0,
        resolution: 513,
        layers: vec![Layer::new(noise)],
        surfaces: vec![Surface::new(Some("Materials/Grass.material".into())), rock],
        ..TerrainFile::default()
    };
    let scene = "format = 1\n\n[[obj]]\nid = 1\nname = \"Hills\"\n[obj.terrain]\ndata = \"Terrains/Hills.terrain\"\n\n\
         [[obj]]\nid = 2\nname = \"Trees\"\nparent = 1\n[obj.foliage]\nmesh = \"builtin:cube\"\n\
         draw_distance = 150.0\n[obj.foliage.grow]\nsurfaces = [\"Materials/Grass.material\"]\nslope = 40.0\n\
         spacing = 8.0\nseparation = 4.0\nchance = 1.0\naligned = false\n\n\
         [[obj]]\nid = 3\nname = \"Eye\"\nposition = [100.0, 80.0, 100.0]\n[obj.camera]\nfov = 60.0\n";
    let files = [
        ("voxear.toml", "[project]\nname = \"Scattered\"\nstart_level = \"Levels/Main.level\"\n".to_string()),
        ("Levels/Main.level", "format = 1\n[[scene]]\nscene = \"Scenes/Hills.scene\"\n".to_string()),
        ("Scenes/Hills.scene", scene.to_string()),
        ("Terrains/Hills.terrain", file.to_text()),
        ("Materials/Grass.material", "color = [0.2, 0.6, 0.1]\n".to_string()),
        ("Materials/Rock.material", "color = [0.5, 0.5, 0.5]\n".to_string()),
    ];
    for (path, text) in files {
        let path = dir.path().join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    dir
}

fn named(game: &Game, name: &str) -> Entity {
    let world = &game.engine.world;
    world.query_ref::<(Entity, &Name)>().into_iter().find(|(_, n)| n.0 == name).unwrap().0
}

/// Ticks until every tile round the camera has its plants.
fn settle(game: &mut Game) {
    for tick in 0..2000 {
        game.tick(1.0 / 60.0, None);
        if terrain_plants::settled(&game.engine.world) && tick >= 3 {
            return;
        }
    }
    panic!("the plants never settled");
}

fn started(dir: &tempfile::TempDir) -> Game {
    let mut game = Game::new(Project::open(dir.path()).unwrap(), Engine::new()).unwrap();
    game.start(None).unwrap();
    settle(&mut game);
    game
}

/// Every plant standing, a line each, in order: what two runs are told apart by.
fn written(plants: &[Plant]) -> Vec<String> {
    plants.iter().map(|plant| format!("{:?} {:.3} {:.3}", plant.position, plant.yaw, plant.scale)).collect()
}

#[test]
fn a_foliage_under_a_terrain_scatters_trees_on_its_grass_round_the_camera_the_same_every_run() {
    let dir = project();
    let mut game = started(&dir);
    let trees = named(&game, "Trees");
    let world = &game.engine.world;
    let tiles = terrain_plants::tiles_of(world, trees);
    assert_eq!(tiles.iter().map(|(tile, _)| *tile).collect::<Vec<_>>(), vec![[0, 0]], "the tile round the camera");
    let (_, holder) = tiles[0];
    // Out of sight, drawn as the Foliage is.
    assert!(world.has::<EditorOnly>(holder));
    assert_eq!(world.get::<voxear_render::Foliage>(holder), world.get::<voxear_render::Foliage>(trees));
    let standing = terrain_plants::standing(world, trees);
    println!("{} trees", standing.len());
    assert!(standing.len() > 1000, "{} trees", standing.len());
    // Each on the ground, where the grass is most of it.
    let mut on_grass = 0;
    for plant in &standing {
        let [x, y, z] = plant.position;
        let ground = voxear_terrain::ground_at(world, x, z).expect("ground under a tree");
        assert!((ground.height - y).abs() < 0.05, "standing on the ground: {y} on {}", ground.height);
        on_grass += usize::from(ground.surface == 0);
    }
    assert!(on_grass as f32 > standing.len() as f32 * 0.9, "{on_grass} of {} on grass", standing.len());
    // None on the rock: there is rock, and trees grow on less of it than of the grass.
    let terrain = world.get::<voxear_terrain::Terrain>(named(&game, "Hills")).unwrap().clone();
    let weights = terrain.weights.as_ref().expect("its surfaces");
    let rocky =
        (0..256 * 256).filter(|i| weights.surface_at(2.0, (i % 256) as f32 * 2.0, (i / 256) as f32 * 2.0) == 1).count();
    assert!(rocky > 2000, "some rock: {rocky}");
    // The same trees every run.
    let again = started(&dir);
    assert_eq!(written(&standing), written(&terrain_plants::standing(&again.engine.world, named(&again, "Trees"))));

    // A tree a script takes away.
    game.engine.world.get_mut::<voxear_scene::Plants>(holder).unwrap().remove(7);
    let left = terrain_plants::standing(&game.engine.world, trees).len();
    assert_eq!(left, standing.len() - 1);

    // The camera moved to the far corner: that tile's trees, and none of the first.
    let eye = named(&game, "Eye");
    let to = |game: &mut Game, x: f32| {
        game.engine.world.get_mut::<Transform>(eye).unwrap().position = voxear_core::math::Vec3::new(x, 80.0, x);
        settle(game);
    };
    to(&mut game, 900.0);
    let tiles = terrain_plants::tiles_of(&game.engine.world, trees);
    assert_eq!(tiles.iter().map(|(tile, _)| *tile).collect::<Vec<_>>(), vec![[1, 1]]);
    assert!(terrain_plants::standing(&game.engine.world, trees).iter().all(|plant| plant.position[0] >= 512.0));
    // Back again: the tree taken away is still gone.
    to(&mut game, 100.0);
    assert_eq!(terrain_plants::standing(&game.engine.world, trees).len(), left, "the tree taken stays gone");
    to(&mut game, 900.0);

    // Grown on every surface once its rule names none: more trees.
    let mut grown_on = |game: &mut Game, surfaces: Vec<String>| {
        let source = game.engine.world.get_mut::<voxear_engine::scene_file::FoliageSource>(trees).unwrap();
        source.0.grow.as_mut().unwrap().surfaces = surfaces;
        settle(game);
        terrain_plants::standing(&game.engine.world, trees).len()
    };
    let all = grown_on(&mut game, Vec::new());
    let grass_only = grown_on(&mut game, vec!["Materials/Grass.material".into()]);
    assert!(all > grass_only, "{all} on every surface, {grass_only} on the grass");
}
