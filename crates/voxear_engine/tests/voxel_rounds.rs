//! A course built in empty endless Voxel Volumes: changes aimed at one
//! volume alone, frames built anchored that hold what hangs from them while
//! the game plays, and a volume's changes captured, reset and put back
//! (headless: no GPU, no scripts).

use voxear_core::math::Vec3;
use voxear_ecs::Entity;
use voxear_engine::{
    Engine, Game, Project,
    voxel_collapse::all_settled,
    voxel_felling::VoxelPieceBody,
    voxel_ghosts,
    voxel_rounds::{apply, apply_waiting, capture, reset},
    voxel_sync::{read_edit, write_edit},
    voxel_volumes::{VoxelEditData, VoxelEditShape, VoxelVolumeSource, set_voxels, shape_edit},
};
use voxear_render::{VoxelKind, VoxelMaterial, VoxelSolids, VoxelVolume};
use voxear_scene::Name;

/// Two empty volumes, no ground of their own, side by side over the same air, and a camera.
const SCENE: &str = "format = 1\n\n[[obj]]\nid = 1\nname = \"Course\"\n[obj.voxel_volume]\nsize = [24.0, 16.0, 24.0]\n\
                     endless = true\nreach = 32.0\nground_on = false\n\n\
                     [[obj]]\nid = 2\nname = \"Other\"\n[obj.voxel_volume]\nsize = [24.0, 16.0, 24.0]\n\
                     endless = true\nreach = 32.0\nground_on = false\n\n\
                     [[obj]]\nid = 3\nname = \"Eye\"\nposition = [8.0, 12.0, -6.0]\n[obj.camera]\n";

fn game() -> (tempfile::TempDir, Game) {
    let dir = tempfile::tempdir().unwrap();
    let files = [
        ("voxear.toml", "[project]\nname = \"Course\"\nstart_level = \"Levels/Main.level\"\n".to_string()),
        ("Levels/Main.level", "format = 1\n[[scene]]\nscene = \"Scenes/Course.scene\"\n".to_string()),
        ("Scenes/Course.scene", SCENE.to_string()),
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

fn volume(game: &Game, name: &str) -> VoxelVolume {
    game.engine.world.get::<VoxelVolume>(named(game, name)).unwrap().clone()
}

fn boxed(at: [f32; 3], size: [f32; 3], fill: VoxelMaterial, anchored: bool) -> VoxelEditData {
    VoxelEditData { shape: VoxelEditShape::Box, at, size, fill: Some(fill), anchored, ..VoxelEditData::default() }
}

/// How many voxels of the box from `low` to `high` (in metres from the volume's corner) are solid, as collision
/// finds them.
fn solid_in(volume: &VoxelVolume, low: Vec3, high: Vec3) -> usize {
    let (low, high) = ((low * 16.0).as_ivec3(), (high * 16.0).as_ivec3());
    let size = high - low;
    let mut solid = vec![false; (size.x * size.y * size.z) as usize];
    VoxelSolids::of(volume).unwrap().fill(low.to_array(), size.to_array(), &mut solid);
    solid.iter().filter(|s| **s).count()
}

fn play(game: &mut Game, seconds: f32) {
    let mut time = 0.0;
    while time < seconds {
        if !all_settled(&game.engine.world) {
            std::thread::sleep(std::time::Duration::from_millis(1000 / 60));
        }
        game.tick(1.0 / 60.0, None);
        time += 1.0 / 60.0;
    }
}

#[test]
fn a_change_aimed_at_one_volume_reaches_it_alone() {
    let (_dir, mut game) = game();
    let course = named(&game, "Course");
    let world = &mut game.engine.world;
    let frame = boxed([8.0, 6.0, 8.0], [4.0, 0.5, 1.0], VoxelMaterial::Ashlar, true);
    assert_eq!(shape_edit(world, &frame, Some(course)), 1);
    let kind = VoxelKind { material: VoxelMaterial::Bricks, tint: None, anchored: true };
    assert_eq!(set_voxels(world, &[Vec3::new(2.03, 2.03, 2.03)], Some(kind), Some(course)), 1);
    let (course, other) = (volume(&game, "Course"), volume(&game, "Other"));
    assert_eq!(course.edits.len(), 1);
    assert!(course.edits[0].anchored, "kept anchored");
    assert!(other.edits.is_empty() && other.changes.is_empty(), "the other volume is untouched");
    assert!(solid_in(&course, Vec3::new(6.0, 6.0, 7.5), Vec3::new(10.0, 6.5, 8.5)) > 8000);
    assert_eq!(solid_in(&other, Vec3::new(0.0, 0.0, 0.0), Vec3::new(12.0, 8.0, 12.0)), 0, "empty air");
    // Not aimed, it reaches both.
    let ball = VoxelEditData { fill: Some(VoxelMaterial::Rock), ..VoxelEditData::ball([3.0, 3.0, 3.0], 0.5, None) };
    assert_eq!(shape_edit(&mut game.engine.world, &ball, None), 2);
}

#[test]
fn a_frame_built_anchored_holds_what_hangs_from_it_while_what_is_not_falls_when_cut() {
    let (_dir, mut game) = game();
    let course = named(&game, "Course");
    let world = &mut game.engine.world;
    // A frame pinned 6 m up, a post of planks hanging under it, and beside it a platform of planks on nothing.
    shape_edit(world, &boxed([8.0, 6.0, 8.0], [4.0, 0.5, 1.0], VoxelMaterial::Ashlar, true), Some(course));
    shape_edit(world, &boxed([8.0, 4.0, 8.0], [0.5, 2.0, 0.5], VoxelMaterial::Planks, false), Some(course));
    shape_edit(world, &boxed([16.0, 6.0, 8.0], [2.0, 0.25, 2.0], VoxelMaterial::Planks, false), Some(course));
    let was = volume(&game, "Course");
    // The post cut through at 5 m, and the platform nicked at a corner, while the game plays.
    let post_cut: Vec<Vec3> = (0..8)
        .flat_map(|x| (0..8).map(move |z| Vec3::new(7.78 + x as f32 / 16.0, 5.03, 7.78 + z as f32 / 16.0)))
        .collect();
    let nick = [Vec3::new(15.03, 6.03, 7.03)];
    let world = &mut game.engine.world;
    set_voxels(world, &post_cut, None, Some(course));
    set_voxels(world, &nick, None, Some(course));
    voxear_engine::voxel_collapse::settle_after(
        world,
        course,
        was,
        Vec3::new(7.0, 4.9, 7.0),
        Vec3::new(17.0, 6.5, 9.0),
        voxear_engine::voxel_felling::CutPieces::Fall,
    );
    play(&mut game, 1.0);
    let now = volume(&game, "Course");
    // The frame and the post over the cut stay; the post under it and the platform come loose.
    assert!(solid_in(&now, Vec3::new(6.0, 6.0, 7.5), Vec3::new(10.0, 6.5, 8.5)) > 8000, "the frame stands");
    assert!(solid_in(&now, Vec3::new(7.75, 5.2, 7.75), Vec3::new(8.25, 5.9, 8.25)) > 80, "the post's top hangs on");
    assert!(solid_in(&now, Vec3::new(7.75, 4.0, 7.75), Vec3::new(8.25, 4.9, 8.25)) < 40, "the post's foot fell");
    assert!(solid_in(&now, Vec3::new(15.0, 6.0, 7.0), Vec3::new(17.0, 6.25, 9.0)) < 40, "the platform fell");
    let falling = game.engine.world.query_ref::<&VoxelPieceBody>().into_iter().filter(|body| body.built).count();
    assert!(falling >= 2, "{falling} pieces fall");
}

#[test]
fn a_volumes_changes_are_captured_reset_and_put_back_as_they_were() {
    let (_dir, mut game) = game();
    let (course, other) = (named(&game, "Course"), named(&game, "Other"));
    let world = &mut game.engine.world;
    for x in 0..20 {
        let step =
            boxed([2.0 + x as f32, 1.0 + x as f32 * 0.25, 8.0], [1.0, 0.25, 2.0], VoxelMaterial::Planks, x % 4 == 0);
        shape_edit(world, &step, Some(course));
    }
    let tinted = VoxelEditData {
        tint: Some([200, 40, 40]),
        ..boxed([12.0, 8.0, 12.0], [3.0, 3.0, 3.0], VoxelMaterial::Bricks, false)
    };
    shape_edit(world, &tinted, Some(course));
    let points: Vec<Vec3> =
        (0..64).map(|i| Vec3::new(12.03 + (i % 8) as f32 / 16.0, 8.03, 12.03 + (i / 8) as f32 / 16.0)).collect();
    set_voxels(world, &points, None, Some(course));
    let kind = VoxelKind { material: VoxelMaterial::Ashlar, tint: None, anchored: true };
    set_voxels(world, &[Vec3::new(1.03, 1.03, 1.03)], Some(kind), Some(course));
    let built = volume(&game, "Course");
    let bytes = capture(&game.engine.world, course).expect("an endless volume");
    eprintln!("21 edits and 65 voxels set: {} bytes", bytes.len());
    assert!(bytes.len() < 1200, "{} bytes", bytes.len());
    // Reset: as its scene made it, empty.
    assert!(reset(&mut game.engine.world, course));
    let empty = volume(&game, "Course");
    assert!(empty.edits.is_empty() && empty.changes.is_empty());
    assert!(game.engine.world.get::<VoxelVolumeSource>(course).unwrap().0.edits.is_empty());
    // Put back: the same edits and voxels, in this volume or another.
    for into in [course, other] {
        assert!(apply(&mut game.engine.world, into, &bytes).unwrap());
        let back = game.engine.world.get::<VoxelVolume>(into).unwrap().clone();
        assert_eq!(back.edits, built.edits);
        assert_eq!(*back.changes, *built.changes);
        assert_eq!(game.engine.world.get::<VoxelVolumeSource>(into).unwrap().0.edits.len(), 21);
    }
    // Applied over changes made since, it puts back just what was captured.
    shape_edit(
        &mut game.engine.world,
        &boxed([4.0, 4.0, 4.0], [1.0, 1.0, 1.0], VoxelMaterial::Rock, false),
        Some(course),
    );
    apply(&mut game.engine.world, course, &bytes).unwrap();
    apply_waiting(&mut game.content, &mut game.engine.world);
    assert_eq!(volume(&game, "Course").edits, built.edits);
    // Bytes that are not changes are refused, and the volume is left as it was.
    assert!(apply(&mut game.engine.world, course, &[9, 9, 9]).is_err());
    assert_eq!(volume(&game, "Course").edits, built.edits);
    // An anchored edit goes over the network as it is kept.
    let mut w = voxear_net::BitWriter::new();
    write_edit(&mut w, &boxed([1.0, 2.0, 3.0], [1.0, 1.0, 1.0], VoxelMaterial::Ashlar, true));
    let sent = w.finish();
    let read = read_edit(&mut voxear_net::BitReader::new(&sent)).unwrap();
    assert!(read.anchored);
}

#[test]
fn a_prints_ghost_fits_in_the_air_and_not_where_something_was_built_or_in_another_volume_alone() {
    let (_dir, mut game) = game();
    let (course, other) = (named(&game, "Course"), named(&game, "Other"));
    shape_edit(
        &mut game.engine.world,
        &boxed([8.0, 2.0, 8.0], [2.0, 2.0, 2.0], VoxelMaterial::Bricks, false),
        Some(course),
    );
    // A crate a metre a side, its origin at the middle of its foot.
    let settings = voxear_render::VoxelPrintSettings::default();
    let crate_print = voxear_render::VoxelPrint::from_voxels(
        [16; 3],
        16,
        Vec3::new(8.0, 0.0, 8.0),
        vec![[150, 110, 60, 255]],
        settings,
        |_| 1,
    );
    let shape = voxel_ghosts::shape_of(&std::sync::Arc::new(crate_print));
    assert_eq!(shape.triangles.len(), 12, "a box's six faces, merged");
    let world = &game.engine.world;
    let fits =
        |at: Vec3, turn: f32, only| voxel_ghosts::fits(world, &shape, at, voxel_ghosts::turn([0.0, turn, 0.0]), only);
    assert!(fits(Vec3::new(4.0, 2.0, 4.0), 0.0, None), "in the air beside the box");
    assert!(!fits(Vec3::new(8.5, 3.0, 8.5), 30.0, None), "in the box");
    assert!(fits(Vec3::new(8.0, 4.0, 8.0), 45.0, None), "standing on its top");
    assert!(fits(Vec3::new(8.5, 3.0, 8.5), 0.0, Some(other)), "in the other volume, empty");
    assert!(!fits(Vec3::new(8.5, 3.0, 8.5), 0.0, Some(course)));
}
