//! A game on a GPU with less memory than its world asks for: a project
//! with an endless Voxel Volume reaching far, played under a cap on
//! the GPU memory the renderer may take, starts and plays with its rings
//! cut rather than failing. Skips itself without a GPU.

use std::{path::Path, sync::Arc};

use voxear_core::math::{Quat, Vec3};
use voxear_engine::{Engine, Game, Project, cameras};
use voxear_render::{Camera, Light, Renderer, RendererSettings, ViewOptions, VoxelGenerator, VoxelGround, VoxelVolume};
use voxear_scene::Transform;

const SIZE: (u32, u32) = (1280, 720);
const MB: u64 = 1 << 20;

/// A project of one empty scene.
fn project() -> tempfile::TempDir {
    let dir = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).unwrap();
    let files = [
        ("voxear.toml", "[project]\nname = \"Capped\"\nstart_level = \"Levels/Main.level\"\n"),
        ("Levels/Main.level", "format = 1\n[[scene]]\nscene = \"Scenes/Main.scene\"\n"),
        ("Scenes/Main.scene", "format = 1\n"),
    ];
    for (path, text) in files {
        let path = dir.path().join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    dir
}

/// Plays the project with rolling hills 3 km round it, the renderer capped at
/// `cap` bytes from the start, until the hills are made and 30 frames more.
fn play(dir: &Path, cap: Option<u64>) -> Option<Renderer> {
    let mut renderer = match Renderer::new_offscreen(SIZE.0, SIZE.1, &RendererSettings::default()) {
        Ok(renderer) => renderer,
        Err(error) => {
            eprintln!("skipping: no usable GPU ({error:#})");
            return None;
        }
    };
    renderer.set_memory_cap(cap);
    let mut game = Game::new(Project::open(dir).unwrap(), Engine::new()).unwrap();
    game.start(Some(&mut renderer)).expect("the game starts");
    let starters = voxear_terrain::generate::starters();
    let world = Arc::new(starters.iter().find(|starter| starter.name == "Rolling Hills").unwrap().world(7, 1.0));
    let floor = world.height_at(0.0, 0.0) - 40.0;
    let volume = VoxelVolume {
        size: Vec3::new(16.0, 48.0, 16.0),
        ground: Some(VoxelGround { grass: 0.5, ..VoxelGround::default() }),
        endless: true,
        reach: 48.0,
        distance: 3000.0,
        ring_size: 2.0,
        generator: Some(VoxelGenerator { world, floor, at: [0.0, 0.0], biomes: None }),
        ..VoxelVolume::default()
    };
    game.engine.world.spawn((volume, Transform::default()));
    let look = Quat::from_rotation_x(15f32.to_radians());
    let eye = Vec3::new(0.0, floor + 40.0 + 30.0, 0.0);
    game.engine.world.spawn((Camera::default(), Transform::new(eye, look, Vec3::ONE)));
    let sun = Quat::from_rotation_arc(Vec3::Z, Vec3::new(0.5, -0.6, 0.3).normalize());
    game.engine.world.spawn((Light::directional(Vec3::ONE, 3.0), Transform::new(Vec3::ZERO, sun, Vec3::ONE)));
    let began = std::time::Instant::now();
    let mut frame = |game: &mut Game, renderer: &mut Renderer| {
        game.tick(1.0 / 60.0, Some(renderer));
        cameras::look_through(&mut game.engine.world, renderer, ViewOptions::default()).expect("cameras");
        renderer.render(&game.engine.world, game.engine.time().elapsed as f32).expect("the game draws");
    };
    for _ in 0..10 {
        frame(&mut game, &mut renderer);
    }
    while renderer.voxel_volumes_making() && began.elapsed().as_secs() < 120 {
        frame(&mut game, &mut renderer);
    }
    for _ in 0..30 {
        frame(&mut game, &mut renderer);
    }
    Some(renderer)
}

#[test]
fn a_game_whose_voxel_world_is_too_large_for_a_capped_gpu_starts_and_plays_with_its_rings_cut() {
    let dir = project();
    let Some(renderer) = play(dir.path(), None) else { return };
    let whole = renderer.memory_use();
    eprintln!("uncapped: {} MB held, the voxel world {} MB", whole.budget.held / MB, whole.voxel_world / MB);
    if !whole.cuts.is_empty() {
        return eprintln!("skipping: other programs hold the GPU's memory, cut uncapped: {:?}", whole.cuts);
    }
    assert!(whole.voxel_world > 256 * MB, "a voxel world worth cutting");
    drop(renderer);
    let cap = whole.budget.held - whole.voxel_world / 2;
    let Some(renderer) = play(dir.path(), Some(cap)) else { return };
    let capped = renderer.memory_use();
    eprintln!("capped at {} MB: {} MB held, cut {:?}", cap / MB, capped.budget.held / MB, capped.cuts);
    assert!(capped.budget.capped && capped.budget.held <= cap);
    assert!(capped.voxel_world < whole.voxel_world);
    assert!(capped.cuts.first().is_some_and(|cut| cut.contains("Voxel Volume")), "{:?}", capped.cuts);
}
