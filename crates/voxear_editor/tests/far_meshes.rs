//! Bake Far Meshes on a small level of pyramids in two cells, as a tool
//! bakes it: `far_meshes.set` writes the level's `[far_meshes]`,
//! `far_meshes.bake` merges the still models into a `.farmeshes` file
//! beside the level, leaving out one whose In far mesh is off and one with a
//! Rigidbody, and puts it on the level at once; the level read again from
//! its files has the same far meshes; an Obj moved after the bake puts its
//! cell out of date, as `far_meshes.status` says, till baked again. Skips
//! itself without a GPU.

use std::{sync::mpsc::TryRecvError, time::Instant};

use serde_json::{Value, json};
use voxear_core::logging::LogCapture;
use voxear_engine::{Project, far_meshes};
use voxear_render::{FarMeshes, Renderer, RendererSettings};
use voxear_scene::Name;

const SIZE: (u32, u32) = (1280, 800);
const PYRAMID: &str = include_str!("../../../samples/Hello/Models/Pyramid.gltf");

fn pyramid(id: u32, name: &str, at: [f32; 3], extra: &str) -> String {
    format!(
        "\n[[obj]]\nid = {id}\nname = \"{name}\"\nposition = {at:?}\nscale = [4.0, 4.0, 4.0]\n[obj.model]\nmodel = \"Models/Pyramid.gltf\"\n{extra}"
    )
}

fn project() -> tempfile::TempDir {
    let mut scene = String::from(
        "format = 1\n\n[[obj]]\nid = 1\nname = \"Main Camera\"\nposition = [0.0, 3.0, -20.0]\n[obj.camera]\nfov = 60.0\n",
    );
    scene += &pyramid(10, "Near A", [5.0, 0.0, 5.0], "");
    scene += &pyramid(11, "Near B", [20.0, 0.0, 10.0], "");
    scene += &pyramid(12, "Near C", [40.0, 0.0, 30.0], "");
    scene += &pyramid(13, "Far A", [300.0, 0.0, 10.0], "");
    scene += &pyramid(14, "Far B", [320.0, 0.0, 40.0], "");
    scene += &pyramid(15, "Left Out", [10.0, 0.0, 60.0], "far_mesh = false\n");
    scene += &pyramid(
        16,
        "Falling",
        [30.0, 10.0, 60.0],
        "[obj.collider]\nshape = \"sphere\"\nradius = 0.5\n[obj.rigidbody]\n",
    );
    let dir = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).unwrap();
    let write = |path: &str, text: &str| {
        let path = dir.path().join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    };
    write("voxear.toml", "[project]\nname = \"Ruins\"\nstart_level = \"Levels/Main.level\"\n");
    write("Levels/Main.level", "format = 1\n[[scene]]\nscene = \"Scenes/Main.scene\"\n");
    write("Scenes/Main.scene", &scene);
    write("Models/Pyramid.gltf", PYRAMID);
    dir
}

fn frame(editor: &mut voxear_editor::Editor, renderer: &mut Renderer) {
    editor.update(renderer, SIZE, 1.0, 1.0 / 60.0).unwrap();
}

/// A call made as a tool makes it, answered once frames have run it.
fn done(editor: &mut voxear_editor::Editor, renderer: &mut Renderer, call: &str, args: Value) -> Value {
    let answer = editor.call(call, args);
    let began = Instant::now();
    loop {
        frame(editor, renderer);
        match answer.try_recv() {
            Ok(answered) => return answered.unwrap_or_else(|error| panic!("{call}: {error}")),
            Err(TryRecvError::Empty) => assert!(began.elapsed().as_secs() < 180, "{call} was not answered"),
            Err(TryRecvError::Disconnected) => panic!("{call} was dropped"),
        }
    }
}

/// The names of the Objs each cell stands for, each cell's sorted.
fn members(editor: &voxear_editor::Editor) -> Vec<Vec<String>> {
    let world = &editor.game.engine.world;
    let far = world.resource::<FarMeshes>().expect("the level has its far meshes");
    far.cells
        .iter()
        .map(|cell| {
            let mut names: Vec<String> = cell
                .members
                .iter()
                .map(|m| world.get::<Name>(m.entity).map_or_else(String::new, |n| n.0.clone()))
                .collect();
            names.sort();
            names
        })
        .collect()
}

#[test]
fn bake_far_meshes_writes_them_beside_the_level_and_they_load_with_it_as_baked() {
    let Some(mut renderer) = Renderer::new_offscreen(SIZE.0, SIZE.1, &RendererSettings::default()).ok() else {
        return eprintln!("skipping: no usable GPU");
    };
    let dir = project();
    let project = Project::open(dir.path()).unwrap();
    let mut editor = voxear_editor::Editor::open_without_memory(project, &mut renderer, LogCapture::default()).unwrap();
    for _ in 0..3 {
        frame(&mut editor, &mut renderer);
    }
    let status = done(&mut editor, &mut renderer, "far_meshes.status", json!({}));
    assert_eq!((status["enabled"].as_bool(), status["cells"].as_u64()), (Some(true), Some(0)), "{status}");
    assert!(status["bytes"].is_null(), "not baked: {status}");

    let set = done(&mut editor, &mut renderer, "far_meshes.set", json!({ "distance": 150.0, "triangles": 5000 }));
    assert_eq!((set["distance"].as_f64(), set["triangles"].as_u64()), (Some(150.0), Some(5000)), "{set}");
    assert_eq!(set["cell_size"].as_f64(), Some(128.0), "left as it was: {set}");
    let level = std::fs::read_to_string(dir.path().join("Levels/Main.level")).unwrap();
    assert!(level.contains("[far_meshes]") && level.contains("distance = 150"), "{level}");

    let baked = done(&mut editor, &mut renderer, "far_meshes.bake", json!({}));
    eprintln!("baked: {baked}");
    assert_eq!(baked["file"], "Levels/Main.farmeshes");
    assert_eq!((baked["cells"].as_u64(), baked["objs"].as_u64()), (Some(2), Some(5)), "{baked}");
    assert!(baked["triangles"].as_u64().unwrap() > 0, "{baked}");
    let bytes = std::fs::read(dir.path().join("Levels/Main.farmeshes")).expect("written beside the level");
    assert_eq!(bytes.len() as u64, baked["bytes"].as_u64().unwrap());
    let file = far_meshes::read(&bytes).unwrap();
    assert_eq!(file.cells.len(), 2);
    let before = members(&editor);
    let names = |list: &[&str]| list.iter().map(|name| name.to_string()).collect::<Vec<_>>();
    assert_eq!(
        before,
        vec![names(&["Near A", "Near B", "Near C"]), names(&["Far A", "Far B"])],
        "neither the one left out nor the one that falls"
    );
    let world = &editor.game.engine.world;
    let first = world.resource::<FarMeshes>().unwrap().clone();
    assert_eq!(first.settings.distance, 150.0);
    for _ in 0..3 {
        frame(&mut editor, &mut renderer);
    }

    // Read again from its files, the level has the same far meshes.
    done(&mut editor, &mut renderer, "scene.reload", json!({}));
    frame(&mut editor, &mut renderer);
    let world = &editor.game.engine.world;
    let again = world.resource::<FarMeshes>().expect("the far meshes, from Levels/Main.farmeshes");
    assert_ne!(again.id(), first.id(), "read afresh");
    assert_eq!(again.triangles(), first.triangles(), "the meshes as baked");
    assert_eq!(again.settings, first.settings, "at the level's settings");
    assert_eq!(members(&editor), before, "each cell standing for the same Objs");
    let status = done(&mut editor, &mut renderer, "far_meshes.status", json!({}));
    assert_eq!((status["cells"].as_u64(), status["objs"].as_u64()), (Some(2), Some(5)), "{status}");
    assert_eq!((status["stale_cells"].as_u64(), status["stale_objs"].as_u64()), (Some(0), Some(0)), "{status}");

    // Moved after the bake: its cell is out of date, and the other is not.
    let world = &editor.game.engine.world;
    let far_a = world.query_ref::<(voxear_ecs::Entity, &Name)>().into_iter().find(|(_, name)| name.0 == "Far A");
    let far_a = far_a.expect("Far A").0;
    let moved = json!({ "obj": { "entity": far_a.to_bits() }, "position": [300.0, 6.0, 10.0] });
    done(&mut editor, &mut renderer, "obj.set", moved);
    frame(&mut editor, &mut renderer);
    let status = done(&mut editor, &mut renderer, "far_meshes.status", json!({}));
    assert_eq!((status["stale_cells"].as_u64(), status["stale_objs"].as_u64()), (Some(1), Some(1)), "{status}");
    let world = &editor.game.engine.world;
    let far = world.resource::<FarMeshes>().unwrap();
    assert!(far.stale.is_stale(1) && !far.stale.is_stale(0), "Far A's cell, not the near one");

    // Baked again, nothing is out of date.
    done(&mut editor, &mut renderer, "far_meshes.bake", json!({}));
    frame(&mut editor, &mut renderer);
    let status = done(&mut editor, &mut renderer, "far_meshes.status", json!({}));
    assert_eq!(status["stale_cells"].as_u64(), Some(0), "{status}");
}
