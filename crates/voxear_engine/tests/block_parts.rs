//! Blocks of parts in a game: a lever opens the door it is linked to and a
//! button opens one for a moment, both moving by their motions; the links
//! and the open door are saved beside the world and come back with it; and
//! a generated world's structures put their doors down turned as each
//! structure stands; and a block of parts painted keeps its shape and the
//! way it stands, a generated slab becoming the painted block's slab; and
//! an item dropped on a slab rests on its top, half a block down; and a
//! pressure plate an item lies on opens a door down a wire, and a delay
//! opens one a while after the lever behind it; and a character walking
//! into a ladder climbs it, slips down holding still, and steps off on top;
//! and a block drawn as a box model stands it on the block turned as it was
//! put, collides as a whole block, plays its open clip while open and takes
//! it away once broken.

use voxear_engine::{Engine, Game, Project};
use voxear_terrain::blocks::{
    BlockWorld,
    file::BlockFile,
    shape::{BlockFacing, BlockHalf, BlockState},
    usable::state_of,
};

const FIELD: &str = "format = 1\n\n[[obj]]\nid = 1\nname = \"Blocks\"\n[obj.block_world]\ndata = \"Blocks/Field.blockworld\"\n";

fn project(file: &BlockFile) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let files = [
        ("voxear.toml", "[project]\nname = \"Parts\"\nstart_level = \"Levels/Main.level\"\n".to_string()),
        ("Levels/Main.level", "format = 1\n[[scene]]\nscene = \"Scenes/Field.scene\"\n".to_string()),
        ("Scenes/Field.scene", FIELD.to_string()),
        ("Blocks/Field.blockworld", file.to_text()),
        ("Blocks/Door.block", "color = [0.5, 0.35, 0.2]\nshape = \"door\"\n".to_string()),
        ("Blocks/Lever.block", "color = [0.4, 0.4, 0.4]\nshape = \"lever\"\n".to_string()),
        ("Blocks/Button.block", "color = [0.4, 0.4, 0.4]\nshape = \"button\"\npress_time = 0.5\n".to_string()),
        ("Blocks/Planks.block", "color = [0.7, 0.5, 0.3]\n".to_string()),
    ];
    for (path, text) in files {
        let path = dir.path().join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    dir
}

fn field(game: &Game) -> voxear_ecs::Entity {
    game.engine.world.query_ref::<(voxear_ecs::Entity, &BlockWorld)>().into_iter().next().expect("the world").0
}

/// Puts `block` placed in `state` at `at`, with a door's upper block over it.
fn put(game: &mut Game, at: [i32; 3], block: &str, state: BlockState) {
    use voxear_engine::blocks::{block_number_state, with_door_halves};
    let entity = field(game);
    let number = block_number_state(&mut game.engine.world, &mut game.content, entity, block, state.to_byte(), true).unwrap();
    let changes = with_door_halves(&mut game.engine.world, &mut game.content, entity, vec![(at, number)]);
    game.engine.world.get_mut::<BlockWorld>(entity).unwrap().set_blocks(changes);
}

fn state_at(game: &Game, at: [i32; 3]) -> BlockState {
    let blocks = game.engine.world.get::<BlockWorld>(field(game)).unwrap();
    state_of(&blocks.faces, blocks.blocks.get(at)).unwrap_or_default()
}

#[test]
fn a_lever_and_a_button_drive_the_doors_they_are_linked_to_and_the_links_are_saved() {
    let mut file = BlockFile::default();
    file.ground.size = [32, 32];
    file.ground.height = 6;
    let dir = project(&file);
    let mut game = Game::new(Project::open(dir.path()).unwrap(), Engine::new()).unwrap();
    game.start(None).unwrap();
    let entity = field(&game);
    let door = BlockState::default();
    put(&mut game, [4, 6, 4], "Blocks/Door.block", door);
    put(&mut game, [8, 6, 4], "Blocks/Door.block", door);
    put(&mut game, [12, 6, 4], "Blocks/Lever.block", BlockState::default_for(voxear_terrain::blocks::block::BlockShape::Lever));
    put(&mut game, [14, 6, 4], "Blocks/Button.block", BlockState::default_for(voxear_terrain::blocks::block::BlockShape::Button));
    assert_eq!(state_at(&game, [4, 7, 4]).half, BlockHalf::Upper, "a door has its upper block");
    let shut_triangles = game.engine.world.get::<BlockWorld>(entity).unwrap().meshes[&[0, 0, 0]].positions.clone();
    {
        let blocks = game.engine.world.get_mut::<BlockWorld>(entity).unwrap();
        assert!(blocks.link([12, 6, 4], [4, 6, 4]) && blocks.link([14, 6, 4], [8, 7, 4]));
    }
    // The lever opens the first door, whole, moving by its motion.
    let used = voxear_engine::blocks::use_block(&mut game.engine.world, &mut game.content, entity, [12, 6, 4]).unwrap();
    assert!(used.now && used.changed == 3, "{used:?}");
    assert!(state_at(&game, [4, 6, 4]).open && state_at(&game, [4, 7, 4]).open && state_at(&game, [12, 6, 4]).on);
    let blocks = game.engine.world.get::<BlockWorld>(entity).unwrap();
    assert_eq!(blocks.moving.len(), 3, "the door's blocks and the lever move");
    assert_ne!(blocks.meshes[&[0, 0, 0]].positions, shut_triangles, "physics stands the open door at its side");
    // The button opens the second for half a second, then shuts it again.
    voxear_engine::blocks::use_block(&mut game.engine.world, &mut game.content, entity, [14, 6, 4]).unwrap();
    assert!(state_at(&game, [8, 6, 4]).open && state_at(&game, [14, 6, 4]).on);
    for _ in 0..20 {
        game.tick(1.0 / 60.0, None);
    }
    assert!(state_at(&game, [8, 6, 4]).open, "still pressed");
    assert!(game.engine.world.get::<BlockWorld>(entity).unwrap().moving.iter().all(|moving| moving.at[0] == 8 || moving.at[0] == 14), "the first door has come to rest");
    for _ in 0..20 {
        game.tick(1.0 / 60.0, None);
    }
    assert!(!state_at(&game, [8, 6, 4]).open && !state_at(&game, [14, 6, 4]).on, "the button let go, the door shut");
    // Saved beside the world, and back with it: the open door, and both links.
    voxear_engine::blocks::keep(&game.engine.world, &mut game.content);
    voxear_engine::blocks::save(&mut game.content, dir.path()).unwrap();
    assert!(dir.path().join("Blocks/Field.blocks").is_file());
    let mut again = Game::new(Project::open(dir.path()).unwrap(), Engine::new()).unwrap();
    again.start(None).unwrap();
    assert!(state_at(&again, [4, 6, 4]).open && state_at(&again, [4, 7, 4]).open && state_at(&again, [12, 6, 4]).on);
    let links = again.engine.world.get::<BlockWorld>(field(&again)).unwrap().link_list();
    assert_eq!(links, vec![([12, 6, 4], [4, 6, 4]), ([14, 6, 4], [8, 7, 4])]);
}

#[test]
fn a_structure_puts_its_doors_down_turned_as_it_stands_and_links_its_lever_to_its_door() {
    use voxear_terrain::{
        blocks::{
            generate::BlockGenerate,
            structure::{GroundFit, ModelLink, PaletteState, StructureDef, StructureModel},
        },
        generate::{Preset, structures::Placement},
    };
    // A hut 3 by 3 by 3 of planks, hollow, with a door in its north wall and a lever in its south wall linked to it.
    let mut blocks = vec![1u16; 27];
    let index = |x: usize, y: usize, z: usize| (y * 3 + z) * 3 + x;
    blocks[index(1, 1, 1)] = 0;
    blocks[index(1, 2, 1)] = 0;
    blocks[index(1, 1, 0)] = 2;
    blocks[index(1, 2, 0)] = 3;
    blocks[index(1, 1, 2)] = 4;
    let palette = vec![
        "Blocks/Planks.block".into(),
        "Blocks/Door.block".into(),
        "Blocks/Door.block".into(),
        "Blocks/Lever.block".into(),
    ];
    let mut model = StructureModel::of([3, 3, 3], palette, &blocks);
    model.links = vec![ModelLink { from: [1, 1, 2], to: [1, 1, 0] }];
    model.states = vec![
        PaletteState { entry: 2, state: BlockState { facing: BlockFacing::North, ..BlockState::default() } },
        PaletteState { entry: 3, state: BlockState { facing: BlockFacing::North, half: BlockHalf::Upper, ..BlockState::default() } },
    ];
    let hut = StructureDef {
        ground: GroundFit::Flatten,
        model: Some(model),
        placement: Placement { spacing: 14.0, separation: 6.0, chance: 1.0, slope: 40.0, ..Placement::default() },
        ..StructureDef::default()
    };
    let mut file = BlockFile::default();
    file.ground.size = [96, 96];
    file.generate = Some(BlockGenerate {
        world: Some("Worlds/Hills.worldgen".into()),
        bottom: -8,
        caves: 0.0,
        structures: vec!["Structures/Hut.structure".into()],
        ..BlockGenerate::default()
    });
    let dir = project(&file);
    std::fs::create_dir_all(dir.path().join("Worlds")).unwrap();
    std::fs::create_dir_all(dir.path().join("Structures")).unwrap();
    std::fs::write(dir.path().join("Worlds/Hills.worldgen"), Preset::RollingHills.world().to_text()).unwrap();
    std::fs::write(dir.path().join("Structures/Hut.structure"), hut.to_text()).unwrap();
    let mut game = Game::new(Project::open(dir.path()).unwrap(), Engine::new()).unwrap();
    game.start(None).unwrap();
    let world = game.engine.world.get::<BlockWorld>(field(&game)).unwrap().clone();
    let doors: Vec<([i32; 3], BlockState)> = (0..96)
        .flat_map(|z| (0..96).flat_map(move |x| (-8..200).map(move |y| [x, y, z])))
        .filter_map(|at| {
            let id = world.blocks.get(at);
            let kind = world.faces.get(usize::from(id))?;
            (kind.shape == voxear_terrain::blocks::block::BlockShape::Door).then(|| (at, BlockState::from_byte(kind.state)))
        })
        .collect();
    let lower: Vec<_> = doors.iter().filter(|(_, state)| state.half == BlockHalf::Lower).collect();
    assert!(lower.len() >= 4, "a door in each hut: {}", lower.len());
    // Each lower block has its upper over it, facing the same way; and the huts stand turned more than one way.
    for (at, state) in &lower {
        let over = doors.iter().find(|(place, _)| *place == [at[0], at[1] + 1, at[2]]);
        assert!(over.is_some_and(|(_, upper)| upper.half == BlockHalf::Upper && upper.facing == state.facing), "{at:?}");
    }
    let mut ways: Vec<BlockFacing> = lower.iter().map(|(_, state)| state.facing).collect();
    ways.sort_by_key(|way| way.index());
    ways.dedup();
    assert!(ways.len() >= 2, "turned as their huts are: {ways:?}");
    // Each hut's lever is linked to its door, two blocks across the hut, turned as the hut is.
    let lever = |at: [i32; 3]| {
        let kind = world.faces.get(usize::from(world.blocks.get(at)));
        kind.is_some_and(|kind| kind.shape == voxear_terrain::blocks::block::BlockShape::Lever)
    };
    for (door, _) in &lower {
        let from = world.links.iter().find(|(_, to)| to.contains(door)).map(|(from, _)| *from);
        let from = from.unwrap_or_else(|| panic!("the door at {door:?} is driven: {:?}", world.links));
        assert!(lever(from), "by its hut's lever at {from:?}");
        let across = (0..3).map(|axis| (from[axis] - door[axis]).abs()).collect::<Vec<_>>();
        assert!(across.contains(&2) && across.iter().sum::<i32>() == 2, "{from:?} to {door:?}");
    }
    // The lever opens the door.
    let (door, _) = lower[0];
    let from = *world.links.iter().find(|(_, to)| to.contains(door)).unwrap().0;
    let entity = field(&game);
    voxear_engine::blocks::use_block(&mut game.engine.world, &mut game.content, entity, from).unwrap();
    assert!(state_at(&game, *door).open, "the lever opened its hut's door");
}

#[test]
fn a_block_of_parts_painted_keeps_its_shape_and_the_way_it_stands() {
    use voxear_engine::blocks::{BlockWorldAsset, block_number_state, painted, resolved};
    use voxear_terrain::{
        blocks::{block::BlockShape, file::BlockKind, generate::BlockGenerate},
        generate::Preset,
    };
    // Generated hills of planks, their top laid in half blocks.
    let mut file = BlockFile::default();
    file.blocks[0] = BlockKind::of("Blocks/Planks.block");
    file.ground.size = [32, 32];
    file.generate = Some(BlockGenerate {
        world: Some("Worlds/Hills.worldgen".into()),
        bottom: -8,
        caves: 0.0,
        slabs: true,
        ..BlockGenerate::default()
    });
    let dir = project(&file);
    std::fs::create_dir_all(dir.path().join("Worlds")).unwrap();
    std::fs::write(dir.path().join("Worlds/Hills.worldgen"), Preset::RollingHills.world().to_text()).unwrap();
    std::fs::write(dir.path().join("Blocks/Stone.block"), "color = [0.5, 0.5, 0.5]\n").unwrap();
    std::fs::write(dir.path().join("Blocks/Slab.block"), "color = [0.6, 0.6, 0.6]\nshape = \"slab\"\n").unwrap();
    std::fs::write(dir.path().join("Blocks/Stairs.block"), "color = [0.6, 0.6, 0.6]\nshape = \"stairs\"\n").unwrap();
    std::fs::write(dir.path().join("Blocks/Steps.block"), "color = [0.7, 0.5, 0.3]\nshape = \"stairs\"\n").unwrap();
    let mut game = Game::new(Project::open(dir.path()).unwrap(), Engine::new()).unwrap();
    game.start(None).unwrap();
    let entity = field(&game);
    // An upright slab facing east and a stair facing west in its upper half, put down by hand.
    let east = BlockState { facing: BlockFacing::East, ..BlockState::default() };
    let upper_west = BlockState { facing: BlockFacing::West, half: BlockHalf::Upper, ..BlockState::default() };
    let world = &mut game.engine.world;
    let upright =
        block_number_state(world, &mut game.content, entity, "Blocks/Slab.block", east.to_byte(), true).unwrap();
    let stair = block_number_state(world, &mut game.content, entity, "Blocks/Stairs.block", upper_west.to_byte(), true)
        .unwrap();
    let asset = game.engine.world.get::<BlockWorldAsset>(entity).unwrap().clone();
    let planks_slab = asset.file.generate.as_ref().unwrap().halves.as_ref().expect("slabs numbered")[1];
    let mut file = asset.file.clone();
    let guid = |game: &mut Game, path: &str| game.content.block(path).unwrap().0;
    let (stone, steps) = (guid(&mut game, "Blocks/Stone.block"), guid(&mut game, "Blocks/Steps.block"));
    let paint = |game: &mut Game, file: &mut BlockFile, with, over| painted(&mut game.content, file, with, over);
    // A generated slab painted with stone is stone's slab, lying low.
    let stone_slab = paint(&mut game, &mut file, stone, planks_slab).expect("stone's slab");
    let drawn = resolved(&mut game.content, &file);
    let kind = drawn.kind(stone_slab).unwrap();
    assert!(kind.slab && kind.shape == BlockShape::Slab && drawn.guid(stone_slab) == Some(stone), "{kind:?}");
    assert_eq!(BlockState::from_byte(kind.state).facing, BlockFacing::Down);
    // Painted again, it is the same number; and a whole block of planks painted is stone itself.
    let held = file.blocks.len();
    assert_eq!(paint(&mut game, &mut file, stone, planks_slab), Some(stone_slab));
    let whole = paint(&mut game, &mut file, stone, 1).expect("stone");
    assert_eq!(file.blocks.len(), held + 1);
    let drawn = resolved(&mut game.content, &file);
    let kind = drawn.kind(whole).unwrap();
    assert!(!kind.slab && kind.shape == BlockShape::Cube, "{kind:?}");
    assert_eq!(drawn.number_of(stone), Some(whole), "stone is placed whole, never as its slab");
    // The upright slab painted with stone is stone's slab standing up facing east, and stays so written and read.
    let stone_upright = paint(&mut game, &mut file, stone, upright).expect("stone's upright slab");
    assert_ne!(stone_upright, stone_slab);
    let read = BlockFile::parse(&file.to_text()).unwrap();
    let drawn = resolved(&mut game.content, &read);
    let kind = drawn.kind(stone_upright).unwrap();
    assert!(kind.slab && BlockState::from_byte(kind.state) == east, "{kind:?}");
    assert_eq!(BlockState::from_byte(drawn.kind(stone_slab).unwrap().state).facing, BlockFacing::Down);
    // The stair painted with other stairs is those, standing as it stood; painted with stone, a cube, it stays a stair.
    let steps_stair = paint(&mut game, &mut file, steps, stair).expect("steps");
    let drawn = resolved(&mut game.content, &file);
    assert_eq!(drawn.guid(steps_stair), Some(steps));
    assert_eq!(BlockState::from_byte(drawn.kind(steps_stair).unwrap().state), upper_west);
    assert_eq!(paint(&mut game, &mut file, stone, stair), None, "stone has no stairs");
}

#[test]
fn an_item_dropped_on_a_slab_rests_on_its_top_half_a_block_down() {
    use voxear_engine::item_drops::{SIZE, drop_item};
    let mut file = BlockFile::default();
    file.ground.size = [16, 16];
    file.ground.height = 6;
    let dir = project(&file);
    std::fs::write(dir.path().join("Blocks/Slab.block"), "color = [0.6, 0.6, 0.6]\nshape = \"slab\"\n").unwrap();
    let mut game = Game::new(Project::open(dir.path()).unwrap(), Engine::new()).unwrap();
    game.start(None).unwrap();
    let low = BlockState::default_for(voxear_terrain::blocks::block::BlockShape::Slab);
    let high = BlockState { facing: BlockFacing::Up, ..BlockState::default() };
    put(&mut game, [4, 6, 4], "Blocks/Slab.block", low);
    put(&mut game, [8, 6, 4], "Blocks/Slab.block", high);
    put(&mut game, [12, 6, 4], "Blocks/Planks.block", BlockState::default());
    let at = |x: f32| voxear_core::math::Vec3::new(x, 9.0, 4.5);
    let drops: Vec<_> = [4.5, 8.5, 12.5]
        .map(|x| drop_item(&mut game.engine.world, "Items/Stone.item", 1, at(x), voxear_core::math::Vec3::ZERO))
        .into();
    for _ in 0..120 {
        game.tick(1.0 / 60.0, None);
    }
    let rests = |entity| game.engine.world.get::<voxear_scene::Transform>(entity).unwrap().position.y - SIZE * 0.5;
    let [on_low, on_high, on_planks] = [rests(drops[0]), rests(drops[1]), rests(drops[2])];
    assert!((on_low - 6.5).abs() < 1e-3, "on the low slab's top: {on_low}");
    assert!((on_high - 7.0).abs() < 1e-3, "on the high slab's: {on_high}");
    assert!((on_planks - 7.0).abs() < 1e-3, "on a whole block's: {on_planks}");
}

#[test]
fn an_item_on_a_pressure_plate_opens_the_door_down_its_wire_and_a_delay_waits_before_it_sends_on() {
    use voxear_engine::item_drops::drop_item;
    use voxear_terrain::blocks::block::BlockShape;
    let mut file = BlockFile::default();
    file.ground.size = [16, 16];
    file.ground.height = 6;
    let dir = project(&file);
    let flat = "shape = \"boxes\"\n[[boxes]]\nfrom = [0, 0, 0]\nto = [16, 1, 16]\n";
    let blocks = [
        ("Blocks/Plate.block", format!("color = [0.5, 0.5, 0.5]\nsignal = \"plate\"\n{flat}")),
        ("Blocks/Wire.block", format!("color = [0.7, 0.1, 0.1]\nsignal = \"wire\"\n{flat}")),
        ("Blocks/Delay.block", format!("color = [0.6, 0.6, 0.6]\nsignal = \"delay\"\npress_time = 0.5\n{flat}")),
    ];
    for (path, text) in blocks {
        std::fs::write(dir.path().join(path), text).unwrap();
    }
    let mut game = Game::new(Project::open(dir.path()).unwrap(), Engine::new()).unwrap();
    game.start(None).unwrap();
    let entity = field(&game);
    let flat = BlockState::default_for(BlockShape::Boxes);
    put(&mut game, [4, 6, 8], "Blocks/Plate.block", flat);
    put(&mut game, [5, 6, 8], "Blocks/Wire.block", flat);
    put(&mut game, [6, 6, 8], "Blocks/Wire.block", flat);
    put(&mut game, [7, 6, 8], "Blocks/Door.block", BlockState::default());
    let tick = |game: &mut Game, frames: usize| {
        for _ in 0..frames {
            game.tick(1.0 / 60.0, None);
        }
    };
    tick(&mut game, 10);
    assert!(!state_at(&game, [7, 6, 8]).open, "shut with nothing on the plate");
    // An item dropped on the plate: the plate sinks, the wire carries its signal, and the door opens whole.
    let at = voxear_core::math::Vec3::new(4.5, 7.5, 8.5);
    let item = drop_item(&mut game.engine.world, "Items/Stone.item", 1, at, voxear_core::math::Vec3::ZERO);
    tick(&mut game, 90);
    assert!(state_at(&game, [4, 6, 8]).is_moved() && state_at(&game, [5, 6, 8]).is_moved());
    assert!(state_at(&game, [7, 6, 8]).open && state_at(&game, [7, 7, 8]).open, "the door opens, both its blocks");
    assert!(voxear_engine::signals::powered(&game.engine.world, entity, [6, 6, 8]));
    // Taken off, the door shuts again.
    game.engine.world.despawn(item);
    tick(&mut game, 5);
    assert!(!state_at(&game, [7, 6, 8]).open && !state_at(&game, [5, 6, 8]).is_moved());

    // A lever behind a delay that sends east, to a door: the door opens half a second after the lever.
    put(&mut game, [10, 6, 12], "Blocks/Lever.block", BlockState::default_for(BlockShape::Lever));
    put(&mut game, [11, 6, 12], "Blocks/Delay.block", BlockState { facing: BlockFacing::West, ..flat });
    put(&mut game, [12, 6, 12], "Blocks/Door.block", BlockState::default());
    tick(&mut game, 2);
    voxear_engine::blocks::use_block(&mut game.engine.world, &mut game.content, entity, [10, 6, 12]).unwrap();
    tick(&mut game, 15);
    assert!(state_at(&game, [10, 6, 12]).on && !state_at(&game, [12, 6, 12]).open, "the delay waits");
    tick(&mut game, 30);
    assert!(state_at(&game, [11, 6, 12]).is_moved() && state_at(&game, [12, 6, 12]).open, "then sends on");
}

#[test]
fn a_character_walking_into_a_ladder_climbs_it_slips_holding_still_and_steps_off_on_top() {
    use std::sync::{Arc, Mutex};
    use voxear_core::math::Vec3;
    use voxear_engine::physics::{CharacterController, PhysicsScene};
    use voxear_scene::Transform;
    const FRAME: f32 = 1.0 / 60.0;
    for climbs in [true, false] {
        let mut file = BlockFile::default();
        file.ground.size = [16, 16];
        file.ground.height = 4;
        let dir = project(&file);
        std::fs::write(dir.path().join("Blocks/Ladder.block"), "color = [0.6, 0.45, 0.3]\nclimbable = true\n").unwrap();
        let mut game = Game::new(Project::open(dir.path()).unwrap(), Engine::new()).unwrap();
        game.start(None).unwrap();
        // A face of ladder blocks five high at x = 8, and a platform behind it as high.
        for y in 4..9 {
            for z in 5..10 {
                put(&mut game, [8, y, z], "Blocks/Ladder.block", BlockState::default());
                for x in 9..13 {
                    put(&mut game, [x, y, z], "Blocks/Planks.block", BlockState::default());
                }
            }
        }
        let controller = CharacterController { climbs, ..CharacterController::default() };
        let walker = game.engine.world.spawn((controller, Transform::from_position(Vec3::new(5.5, 4.05, 7.5))));
        // Walked as a script walks it: across at `going`, falling as gravity pulls.
        let going = Arc::new(Mutex::new(Vec3::ZERO));
        let walked = going.clone();
        game.engine.schedule.add_system("Update", "walk", move |world| {
            let Some(mut physics) = world.remove_resource::<PhysicsScene>() else { return };
            let across = *walked.lock().unwrap();
            physics.move_character(world, walker, across - Vec3::Y * 4.0, FRAME);
            world.insert_resource(physics);
        });
        let height = |game: &Game| game.engine.world.get::<Transform>(walker).unwrap().position;
        let mut run = |game: &mut Game, across: Vec3, frames: usize| {
            *going.lock().unwrap() = across;
            for _ in 0..frames {
                game.tick(FRAME, None);
            }
        };
        // Into the ladder, a second and a half.
        run(&mut game, Vec3::X * 3.0, 90);
        let up = height(&game);
        if !climbs {
            assert!((up.y - 4.0).abs() < 0.1 && up.x < 8.0, "one that does not climb stays at the foot: {up}");
            continue;
        }
        assert!(up.y > 5.0 && up.y < 8.0 && up.x < 8.0, "it climbed part way: {up}");
        let climbing = game.engine.world.resource::<PhysicsScene>().unwrap().character_climbing(walker);
        assert!(climbing, "holding on");
        // Holding still, it slips down slowly rather than falls.
        run(&mut game, Vec3::ZERO, 30);
        let held = height(&game);
        assert!(held.y < up.y && up.y - held.y < 0.5, "slipped from {up} to {held}");
        // On again, over the top and onto the platform.
        run(&mut game, Vec3::X * 3.0, 180);
        let top = height(&game);
        assert!((top.y - 9.0).abs() < 0.1 && top.x > 9.0, "on the platform: {top}");
    }
}

#[test]
fn a_shelf_holds_an_item_on_its_top_keeps_it_in_a_save_and_lets_it_fall_once_broken() {
    use voxear_core::math::Vec3;
    use voxear_engine::{
        held_items::{Held, held_at, hold},
        item_drops::{ItemDrop, SIZE, near},
        loose_saves,
    };
    use voxear_scene::Transform;
    let mut file = BlockFile::default();
    file.ground.size = [16, 16];
    file.ground.height = 6;
    let dir = project(&file);
    std::fs::write(dir.path().join("Blocks/Shelf.block"), "color = [0.6, 0.45, 0.3]\nshape = \"slab\"\nholds = true\n")
        .unwrap();
    let mut game = Game::new(Project::open(dir.path()).unwrap(), Engine::new()).unwrap();
    game.start(None).unwrap();
    let shelf = [4, 6, 4];
    let low = BlockState::default_for(voxear_terrain::blocks::block::BlockShape::Slab);
    put(&mut game, shelf, "Blocks/Shelf.block", low);
    put(&mut game, [8, 6, 4], "Blocks/Planks.block", BlockState::default());
    let blocks = field(&game);
    let world = &mut game.engine.world;
    // Planks hold nothing; the shelf one item.
    assert_eq!(hold(world, blocks, [8, 6, 4], "Items/Stone.item", 1), None);
    let book = hold(world, blocks, shelf, "Items/Book.item", 2).expect("the shelf holds it");
    assert_eq!(hold(world, blocks, shelf, "Items/Stone.item", 1), None, "one at a time");
    assert_eq!(held_at(world, blocks, shelf), Some(book));
    // It stands on the slab's top, half a block down, and stays there: no pickup takes it up.
    for _ in 0..120 {
        game.tick(1.0 / 60.0, None);
    }
    let place = game.engine.world.get::<Transform>(book).unwrap().position;
    assert!((place - Vec3::new(4.5, 6.5 + SIZE * 0.5, 4.5)).length() < 1e-3, "on the shelf: {place}");
    assert!(near(&game.engine.world, place, 2.0).is_empty(), "not lying loose");
    // A save keeps it held by its shelf.
    let saved = loose_saves::capture(&game.engine.world, blocks);
    assert_eq!(loose_saves::put_back(&mut game.engine.world, blocks, &saved).unwrap(), 1);
    game.tick(1.0 / 60.0, None);
    let back = held_at(&game.engine.world, blocks, shelf).expect("held again");
    let kept = game.engine.world.get::<ItemDrop>(back).map(|drop| (drop.item.clone(), drop.count));
    assert_eq!(kept, Some(("Items/Book.item".to_string(), 2)));
    // The shelf broken, it falls to the ground under it.
    game.engine.world.get_mut::<BlockWorld>(blocks).unwrap().set_blocks(vec![(shelf, 0)]);
    for _ in 0..120 {
        game.tick(1.0 / 60.0, None);
    }
    assert!(!game.engine.world.has::<Held>(back));
    let fallen = game.engine.world.get::<Transform>(back).unwrap().position;
    assert!((fallen.y - SIZE * 0.5 - 6.0).abs() < 1e-3, "on the ground: {fallen}");
}

#[test]
fn a_chest_drawn_as_its_box_model_stands_turned_on_its_block_opens_with_its_clip_and_goes_once_broken() {
    use voxear_core::math::Vec3;
    use voxear_engine::{animation::Animator, block_models::{BlockModel, model_at}, blocks::use_block};
    use voxear_render::BoxModel;
    use voxear_scene::{Destroying, Transform};
    let mut file = BlockFile::default();
    file.ground.size = [16, 16];
    file.ground.height = 6;
    let dir = project(&file);
    let mut chest = BoxModel::default();
    let body = chest.add_bone("Body", None, Vec3::ZERO);
    chest.add_box(body, Vec3::new(-7.0, 0.0, -7.0), [14, 10, 14], [0, 0]);
    std::fs::create_dir_all(dir.path().join("Models")).unwrap();
    std::fs::write(dir.path().join("Models/Chest.boxmodel"), chest.to_text()).unwrap();
    let block = "color = [0.6, 0.4, 0.2]\nmodel = \"Models/Chest.boxmodel\"\nopen_clip = \"Models/Chest.boxmodel#clip:Open\"\n\
                 usable = true\n";
    std::fs::write(dir.path().join("Blocks/Chest.block"), block).unwrap();
    let mut game = Game::new(Project::open(dir.path()).unwrap(), Engine::new()).unwrap();
    game.start(None).unwrap();
    let at = [4, 6, 4];
    put(&mut game, at, "Blocks/Chest.block", BlockState { facing: BlockFacing::East, ..BlockState::default() });
    game.tick(1.0 / 60.0, None);
    let blocks = field(&game);
    let obj = model_at(&game.engine.world, blocks, at).expect("an Obj draws the chest");
    let placed = *game.engine.world.get::<Transform>(obj).unwrap();
    assert!((placed.position - Vec3::new(4.5, 6.0, 4.5)).length() < 1e-4, "on its floor: {}", placed.position);
    // Its front, +Z, turned the way the block faces: east.
    let front = placed.rotation * Vec3::Z;
    assert!((front - Vec3::X).length() < 1e-4, "facing east: {front}");
    // Drawn by its model alone, it collides as a whole block: something put on it stands on its top.
    let world = game.engine.world.get::<BlockWorld>(blocks).unwrap();
    let kind = &world.faces[usize::from(world.blocks.get(at))];
    assert!(kind.model && kind.covers == 0, "its faces are the model's, hiding none beside it");
    let top = voxear_terrain::blocks::ground_top(&world.blocks, &world.faces, at, (4.5, 4.5));
    assert_eq!(top, Some(7.0));
    // Opened, it plays its clip, the same Obj still drawing it; shut, it goes back to rest.
    use_block(&mut game.engine.world, &mut game.content, blocks, at).expect("a chest is used");
    game.tick(1.0 / 60.0, None);
    assert_eq!(model_at(&game.engine.world, blocks, at), Some(obj));
    let clip = |game: &Game| game.engine.world.get::<Animator>(obj).map(|animator| animator.clip.clone());
    assert_eq!(clip(&game).as_deref(), Some("Models/Chest.boxmodel#clip:Open"));
    use_block(&mut game.engine.world, &mut game.content, blocks, at).unwrap();
    game.tick(1.0 / 60.0, None);
    assert_eq!(clip(&game).as_deref(), Some(""));
    assert_eq!(game.engine.world.get::<BlockModel>(obj).map(|drawn| drawn.at), Some(at));
    // Broken, its Obj goes with it.
    game.engine.world.get_mut::<BlockWorld>(blocks).unwrap().set_blocks(vec![(at, 0)]);
    game.tick(1.0 / 60.0, None);
    assert_eq!(model_at(&game.engine.world, blocks, at), None);
    assert!(!game.engine.world.is_alive(obj) || game.engine.world.has::<Destroying>(obj));
}
