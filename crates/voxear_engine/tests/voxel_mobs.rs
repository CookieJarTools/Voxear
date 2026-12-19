//! What grows and walks on an endless Voxel Volume made by a starter
//! generator, in a game: its trees and cover keep to the World Areas of its
//! level, and its mobs spawn on its ground round the camera, within the
//! areas they keep to, walk it, and go once the camera is far (headless: no
//! GPU, no scripts).

use voxear_assets::AssetGuid;
use voxear_core::math::Vec3;
use voxear_ecs::Entity;
use voxear_engine::{
    Engine, Game, Project,
    block_mob::BlockMob,
    voxel_mobs::{VoxelMobSpawned, VoxelMobsData},
    voxel_volumes::{VoxelCoverData, VoxelVolumeSource},
};
use voxear_render::{VoxelCoverKind, VoxelMaterial, VoxelVolume};
use voxear_scene::{Name, Transform};

/// A Rolling Hills volume with its corner at the world's middle, a camera over it, and a World Area west of X 0.
const SCENE: &str = "format = 1\n\n[[obj]]\nid = 1\nname = \"Ground\"\n[obj.voxel_volume]\nsize = [16.0, 64.0, 16.0]\n\
                     endless = true\nreach = 48.0\ngenerator = \"Worlds/Hills.worldgen\"\n\n[[obj]]\nid = 2\n\
                     name = \"Eye\"\nposition = [0.0, 60.0, 0.0]\n[obj.camera]\n\n[[obj]]\nid = 3\nname = \"Pasture\"\n\
                     [obj.world_area]\noutline = [[-400.0, -400.0], [0.0, -400.0], [0.0, 400.0], [-400.0, 400.0]]\n";

const SHEEP: &str = "format = 1\n\n[[obj]]\nid = 1\nname = \"Sheep\"\n[obj.character]\n[obj.block_mob]\nwander = 6.0\n";

fn game() -> (tempfile::TempDir, Game) {
    let dir = tempfile::tempdir().unwrap();
    let files = [
        ("voxear.toml", "[project]\nname = \"Flock\"\nstart_level = \"Levels/Main.level\"\n".to_string()),
        ("Levels/Main.level", "format = 1\n[[scene]]\nscene = \"Scenes/Hills.scene\"\n".to_string()),
        ("Scenes/Hills.scene", SCENE.to_string()),
        ("Worlds/Hills.worldgen", voxear_terrain::generate::Preset::RollingHills.world().to_text()),
        ("Mobs/Sheep.prefab", SHEEP.to_string()),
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

/// Gives the Pasture area the tag `tag`, and the volume `change`d.
fn rule(game: &mut Game, tag: AssetGuid, change: impl FnOnce(&mut voxear_engine::voxel_volumes::VoxelVolumeData)) {
    let pasture = named(game, "Pasture");
    let area = game.engine.world.get_mut::<voxear_engine::world_areas::WorldArea>(pasture).unwrap();
    area.tags = vec![voxear_engine::world_areas::AreaEntry { tag: Some(tag), ..Default::default() }];
    let ground = named(game, "Ground");
    let mut data = game.engine.world.get::<VoxelVolumeSource>(ground).unwrap().0.clone();
    change(&mut data);
    voxear_engine::voxel_volumes::set(&mut game.content, &mut game.engine.world, ground, data);
}

fn spawned(game: &Game) -> Vec<(Entity, Vec3)> {
    game.engine
        .world
        .query_ref::<(Entity, &VoxelMobSpawned, &Transform)>()
        .into_iter()
        .map(|(entity, _, place)| (entity, place.position))
        .collect()
}

#[test]
fn trees_and_crops_kept_to_an_area_are_given_its_outline_from_the_volumes_corner() {
    let (_dir, mut game) = game();
    let tag = AssetGuid::from_u128(0x5A57_0000);
    rule(&mut game, tag, |data| {
        let mut wheat = VoxelCoverData::of(VoxelCoverKind::Wheat);
        wheat.within = vec![tag];
        data.cover = vec![wheat];
    });
    // The volume's Obj moved: the area is laid out from its corner again.
    let ground = named(&game, "Ground");
    game.engine.world.get_mut::<Transform>(ground).unwrap().position = Vec3::new(10.0, 0.0, -5.0);
    game.tick(1.0 / 60.0, None);
    let volume = game.engine.world.get::<VoxelVolume>(ground).unwrap();
    assert_eq!(volume.areas.len(), 1, "the pasture reaches the volume");
    assert_eq!(volume.areas[0].tags, vec![tag.to_u128()]);
    assert_eq!(volume.areas[0].outline[1], [-10.0, -395.0], "from the volume's corner");
    assert_eq!(volume.cover[0].areas.within, vec![tag.to_u128()]);
    // Set again from its data, it keeps its areas until they are found again.
    let data = game.engine.world.get::<VoxelVolumeSource>(ground).unwrap().0.clone();
    voxear_engine::voxel_volumes::set(&mut game.content, &mut game.engine.world, ground, data);
    assert_eq!(game.engine.world.get::<VoxelVolume>(ground).unwrap().areas.len(), 1);
    // Written and read back as it was.
    let written = toml::to_string(&game.engine.world.get::<VoxelVolumeSource>(ground).unwrap().0).unwrap();
    assert!(written.contains("kind = \"wheat\"") && written.contains("within"), "{written}");
}

#[test]
fn mobs_spawn_on_a_volumes_ground_round_the_camera_within_their_area_and_wander_it() {
    let (_dir, mut game) = game();
    let sheep = game.content.db().guid_of("Mobs/Sheep.prefab").unwrap();
    let tag = AssetGuid::from_u128(0x5A57_0001);
    rule(&mut game, tag, |data| {
        let flock = VoxelMobsData {
            prefab: Some(sheep),
            per_hectare: 40.0,
            most: 5,
            near: 8.0,
            far: 30.0,
            on: vec![VoxelMaterial::Grass],
            within: vec![tag],
            ..VoxelMobsData::default()
        };
        data.mobs = vec![flock];
    });
    let started = std::time::Instant::now();
    for _ in 0..240 {
        game.tick(1.0 / 60.0, None);
    }
    let took = started.elapsed();
    let ground = named(&game, "Ground");
    let volume = game.engine.world.get::<VoxelVolume>(ground).unwrap().clone();
    let corner = game.engine.world.get::<Transform>(ground).unwrap().position;
    let flock = spawned(&game);
    eprintln!("{} spawned in {took:?} of 4 s", flock.len());
    assert_eq!(flock.len(), 5, "as many as it may have");
    for &(sheep, at) in &flock {
        let flat = Vec3::new(at.x, 0.0, at.z).length();
        // Spawned between near and far, and wandered a little since.
        assert!((2.0..=37.0).contains(&flat), "between near and far of the camera: {at}");
        assert!(at.x < 6.0, "in the pasture, west of X 0: {at}");
        let (top, material) = voxear_render::voxel_ground_at(&volume, at.x - corner.x, at.z - corner.z).unwrap();
        assert_eq!(material, VoxelMaterial::Grass);
        assert!((at.y - corner.y - top).abs() < 1.5, "on the ground: at {at}, its top {top}");
        assert!(game.engine.world.get::<BlockMob>(sheep).is_some(), "a Block Mob to walk");
    }
    // They wander about where they were spawned, on the ground.
    let before: Vec<Vec3> = flock.iter().map(|(_, at)| *at).collect();
    for _ in 0..600 {
        game.tick(1.0 / 60.0, None);
    }
    let after = spawned(&game);
    let moved = after.iter().zip(&before).filter(|((_, now), was)| now.distance(**was) > 0.5).count();
    eprintln!("{moved} of {} moved", after.len());
    assert!(moved >= 2, "they wander: {moved} moved");
    for &(_, at) in &after {
        let (top, _) = voxear_render::voxel_ground_at(&volume, at.x - corner.x, at.z - corner.z).unwrap();
        assert!((at.y - corner.y - top).abs() < 1.5, "still on the ground: at {at}, its top {top}");
    }
    // The camera gone far away: they go, and others come round it.
    let eye = named(&game, "Eye");
    game.engine.world.get_mut::<Transform>(eye).unwrap().position = Vec3::new(-600.0, 80.0, 0.0);
    for _ in 0..120 {
        game.tick(1.0 / 60.0, None);
    }
    let now = spawned(&game);
    assert!(now.iter().all(|(_, at)| at.x < -500.0), "those left behind are gone: {now:?}");
}

/// Ways that go by a corner of their own, counting how often they are asked.
struct ByCorner(std::sync::atomic::AtomicUsize);

impl voxear_engine::voxel_ways::VoxelWays for ByCorner {
    fn way(
        &self,
        _: &voxear_ecs::World,
        _: voxear_scene::DimensionId,
        from: Vec3,
        to: Vec3,
        _: &voxear_engine::voxel_ways::VoxelWalker,
    ) -> Option<voxear_engine::voxel_ways::VoxelWay> {
        self.0.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let corner = Vec3::new(from.x, to.y, to.z);
        Some(voxear_engine::voxel_ways::VoxelWay::straight(vec![from, corner, to], true))
    }
}

#[test]
fn a_mob_on_a_volume_walks_the_ways_a_navigation_set_in_the_world_finds() {
    let (dir, mut game) = game();
    let ways = std::sync::Arc::new(ByCorner(std::sync::atomic::AtomicUsize::new(0)));
    voxear_engine::voxel_ways::set(&mut game.engine.world, ways.clone());
    let placed = voxear_scene::Placement { position: Vec3::new(-10.0, 50.0, 0.0), rotation: Default::default() };
    let _ = dir;
    let sheep = game.instantiate("Mobs/Sheep.prefab", None, Some(placed), None).unwrap();
    // Down on the ground first, then sent east and north.
    for _ in 0..120 {
        game.tick(1.0 / 60.0, None);
    }
    let start = game.engine.world.get::<Transform>(sheep).unwrap().position;
    game.engine.world.get_mut::<BlockMob>(sheep).unwrap().move_to(start + Vec3::new(4.0, 0.0, 4.0));
    let mut left_line = false;
    for _ in 0..240 {
        game.tick(1.0 / 60.0, None);
        let at = game.engine.world.get::<Transform>(sheep).unwrap().position;
        // Going by the corner, it first walks north along its own X.
        left_line |= (at.z - start.z) > 1.0 && (at.x - start.x).abs() < 0.5;
    }
    let asked = ways.0.load(std::sync::atomic::Ordering::Relaxed);
    let at = game.engine.world.get::<Transform>(sheep).unwrap().position;
    assert!(asked > 0, "the navigation set was asked");
    assert!(left_line, "it went by the corner the ways gave, now at {at} from {start}");
    assert!(Vec3::new(at.x - start.x - 4.0, 0.0, at.z - start.z - 4.0).length() < 1.0, "it got there: {at}");
}

#[test]
fn a_mob_sent_past_a_wall_on_a_volume_walks_round_it_by_the_ways_found_over_its_voxels() {
    let (_dir, mut game) = game();
    let placed = voxear_scene::Placement { position: Vec3::new(-10.0, 50.0, 0.0), rotation: Default::default() };
    let sheep = game.instantiate("Mobs/Sheep.prefab", None, Some(placed), None).unwrap();
    game.engine.world.get_mut::<BlockMob>(sheep).unwrap().wander = 0.0;
    // Down on the ground: still for half a second.
    let (mut still, mut last) = (0, placed.position);
    for _ in 0..60 * 20 {
        game.tick(1.0 / 60.0, None);
        let at = game.engine.world.get::<Transform>(sheep).unwrap().position;
        still = if (at - last).length() < 1e-3 { still + 1 } else { 0 };
        last = at;
        if still > 30 {
            break;
        }
    }
    assert!(still > 30, "it came to rest on the ground, at {last}");
    let start = game.engine.world.get::<Transform>(sheep).unwrap().position;
    // A wall of rock 3 m east of it, 2.5 m tall and 10 m long across its way.
    let wall = voxear_engine::voxel_volumes::VoxelEditData::boxed(
        (start + Vec3::new(3.0, -1.0, 1.5)).to_array(),
        [0.5, 3.5, 10.0],
        [0.0; 3],
        Some(VoxelMaterial::Rock),
    );
    assert_eq!(voxear_engine::voxel_volumes::shape_edit(&mut game.engine.world, &wall, None), 1);
    // A game's ticks here come faster than the cells are made: each waits for them.
    let tick = |game: &mut Game| {
        game.tick(1.0 / 60.0, None);
        voxear_engine::voxel_nav::settle(&mut game.engine.world, std::time::Duration::from_secs(30));
    };
    tick(&mut game);
    let goal = start + Vec3::new(6.0, 0.0, 0.0);
    game.engine.world.get_mut::<BlockMob>(sheep).unwrap().move_to(goal);
    let (mut through, mut round) = (false, false);
    let mut last = start;
    for _ in 0..60 * 30 {
        tick(&mut game);
        let at = game.engine.world.get::<Transform>(sheep).unwrap().position;
        let wall_x = start.x + 3.0;
        if (last.x - wall_x).signum() != (at.x - wall_x).signum() {
            through |= (at.z - start.z - 1.5).abs() < 4.8;
            round |= at.z - start.z < -3.0 || at.z - start.z > 6.2;
        }
        last = at;
    }
    let at = game.engine.world.get::<Transform>(sheep).unwrap().position;
    assert!(!through, "it never walked through the wall, now at {at} from {start}");
    assert!(round, "it went round an end of the wall, now at {at} from {start}");
    let off = Vec3::new(at.x - goal.x, 0.0, at.z - goal.z).length();
    assert!(off < 1.0, "it got there: {at} for {goal}");
}

/// Ways that take a while to find, as a long search over voxel ground does, each noting whether it was found on the
/// thread the game ticks on.
struct Slow(std::sync::Arc<SlowCounts>);

struct SlowCounts {
    game: std::thread::ThreadId,
    found: std::sync::atomic::AtomicUsize,
    on_game: std::sync::atomic::AtomicUsize,
}

impl voxear_engine::voxel_ways::VoxelWays for Slow {
    fn way(
        &self,
        world: &voxear_ecs::World,
        dimension: voxear_scene::DimensionId,
        from: Vec3,
        to: Vec3,
        walker: &voxear_engine::voxel_ways::VoxelWalker,
    ) -> Option<voxear_engine::voxel_ways::VoxelWay> {
        self.search(world, dimension, from, to, walker)()
    }

    fn search(
        &self,
        _: &voxear_ecs::World,
        _: voxear_scene::DimensionId,
        from: Vec3,
        to: Vec3,
        _: &voxear_engine::voxel_ways::VoxelWalker,
    ) -> voxear_engine::voxel_ways::VoxelSearch {
        let counts = self.0.clone();
        Box::new(move || {
            std::thread::sleep(std::time::Duration::from_millis(4));
            counts.found.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            if std::thread::current().id() == counts.game {
                counts.on_game.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            }
            Some(voxear_engine::voxel_ways::VoxelWay::straight(vec![from, to], true))
        })
    }
}

#[test]
fn a_flock_sent_at_once_on_a_volume_has_its_ways_found_off_the_games_thread_and_gets_there() {
    let (_dir, mut game) = game();
    let counts = std::sync::Arc::new(SlowCounts {
        game: std::thread::current().id(),
        found: Default::default(),
        on_game: Default::default(),
    });
    voxear_engine::voxel_ways::set(&mut game.engine.world, std::sync::Arc::new(Slow(counts.clone())));
    let flock: Vec<Entity> = (0..24)
        .map(|n| {
            let position = Vec3::new(-10.0 - (n % 6) as f32 * 1.5, 50.0, (n / 6) as f32 * 1.5);
            let placed = voxear_scene::Placement { position, rotation: Default::default() };
            let sheep = game.instantiate("Mobs/Sheep.prefab", None, Some(placed), None).unwrap();
            game.engine.world.get_mut::<BlockMob>(sheep).unwrap().wander = 0.0;
            sheep
        })
        .collect();
    for _ in 0..120 {
        game.tick(1.0 / 60.0, None);
    }
    let goal = Vec3::new(-14.0, 0.0, 12.0);
    let starts: Vec<Vec3> =
        flock.iter().map(|sheep| game.engine.world.get::<Transform>(*sheep).unwrap().position).collect();
    for sheep in &flock {
        game.engine.world.get_mut::<BlockMob>(*sheep).unwrap().move_to(goal);
    }
    let (found, on_game) = (
        counts.found.load(std::sync::atomic::Ordering::Relaxed),
        counts.on_game.load(std::sync::atomic::Ordering::Relaxed),
    );
    // The step they are all sent in begins every search and waits for none: 24 of 4 ms here would be 96.
    let began = std::time::Instant::now();
    game.tick(1.0 / 60.0, None);
    let took = began.elapsed();
    for _ in 0..600 {
        game.tick(1.0 / 60.0, None);
    }
    let found = counts.found.load(std::sync::atomic::Ordering::Relaxed) - found;
    let on_game = counts.on_game.load(std::sync::atomic::Ordering::Relaxed) - on_game;
    assert!(found >= flock.len(), "a way was found for each of them: {found}");
    assert_eq!(on_game, 0, "none was found on the game's thread, of {found}");
    assert!(took < std::time::Duration::from_millis(60), "the step they were sent in took {took:?}");
    for (sheep, start) in flock.iter().zip(starts) {
        let at = game.engine.world.get::<Transform>(*sheep).unwrap().position;
        let (was, now) = (
            Vec3::new(start.x - goal.x, 0.0, start.z - goal.z).length(),
            Vec3::new(at.x - goal.x, 0.0, at.z - goal.z).length(),
        );
        assert!(now < was - 3.0 || now < 3.0, "each walked toward the goal: {start} to {at}, for {goal}");
    }
}
