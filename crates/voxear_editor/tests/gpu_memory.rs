//! The editor on a GPU with less memory than its scene asks for: a copy of
//! Hello with an endless Voxel Volume reaching far, opened again under a cap
//! on the GPU memory the renderer may take. It opens and draws with its
//! rings cut, and `gpu_memory.get` shows the memory against the cap and
//! what was cut. Skips itself without a GPU.

use std::{
    path::Path,
    sync::mpsc::TryRecvError,
    time::{Duration, Instant},
};

use serde_json::{Value, json};
use voxear_core::logging::LogCapture;
use voxear_editor::Editor;
use voxear_engine::Project;
use voxear_render::{Renderer, RendererSettings};

const SIZE: (u32, u32) = (1280, 800);
const PATIENCE: Duration = Duration::from_secs(120);
const MB: u64 = 1 << 20;

/// A copy of Hello without its scripts, and a world generator.
fn hello_copy() -> tempfile::TempDir {
    fn copy(from: &Path, to: &Path) {
        std::fs::create_dir_all(to).unwrap();
        for entry in std::fs::read_dir(from).unwrap().flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with('.') || name == "bin" || name == "obj" {
                continue;
            }
            if entry.path().is_dir() {
                copy(&entry.path(), &to.join(&name));
            } else {
                std::fs::copy(entry.path(), to.join(&name)).unwrap();
            }
        }
    }
    let dir = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).unwrap();
    copy(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../samples/Hello"), dir.path());
    let file = dir.path().join("voxear.toml");
    let project = std::fs::read_to_string(&file).unwrap();
    std::fs::write(&file, project.lines().filter(|line| !line.starts_with("scripts")).collect::<Vec<_>>().join("\n"))
        .unwrap();
    let starters = voxear_terrain::generate::starters();
    let hills = starters.iter().find(|starter| starter.name == "Rolling Hills").unwrap().world(7, 1.0);
    std::fs::create_dir_all(dir.path().join("Worlds")).unwrap();
    std::fs::write(dir.path().join("Worlds/Hills.worldgen"), hills.to_text()).unwrap();
    dir
}

/// The editor on `dir`, its renderer capped at `cap` bytes from the start.
fn open(dir: &Path, cap: Option<u64>) -> Option<(Renderer, Editor)> {
    let mut renderer = match Renderer::new_offscreen(SIZE.0, SIZE.1, &RendererSettings::default()) {
        Ok(renderer) => renderer,
        Err(error) => {
            eprintln!("skipping: no usable GPU ({error:#})");
            return None;
        }
    };
    renderer.set_memory_cap(cap);
    let project = Project::open(dir).unwrap();
    let mut editor = Editor::open_without_memory(project, &mut renderer, LogCapture::default()).unwrap();
    frames(&mut editor, &mut renderer, 2);
    Some((renderer, editor))
}

fn frames(editor: &mut Editor, renderer: &mut Renderer, count: u32) {
    for _ in 0..count {
        editor.update(renderer, SIZE, 1.0, 1.0 / 60.0).expect("the editor draws");
    }
}

fn done(editor: &mut Editor, renderer: &mut Renderer, call: &str, args: Value) -> Value {
    let answer = editor.call(call, args);
    let began = Instant::now();
    loop {
        frames(editor, renderer, 1);
        match answer.try_recv() {
            Ok(answered) => return answered.unwrap_or_else(|error| panic!("{call}: {error}")),
            Err(TryRecvError::Empty) => assert!(began.elapsed() < PATIENCE, "{call} was not answered"),
            Err(TryRecvError::Disconnected) => panic!("{call} was dropped"),
        }
    }
}

/// Draws until the voxel world is made, and a few frames more.
fn settle(editor: &mut Editor, renderer: &mut Renderer) {
    let began = Instant::now();
    frames(editor, renderer, 10);
    while renderer.voxel_volumes_making() && began.elapsed() < PATIENCE {
        frames(editor, renderer, 1);
    }
    frames(editor, renderer, 20);
}

#[test]
fn the_editor_opens_a_voxel_world_too_large_for_a_capped_gpu_with_its_rings_cut() {
    let dir = hello_copy();
    // Uncapped: an endless volume reaching 6 km in rings twice as far each, saved with the scene.
    let Some((mut renderer, mut editor)) = open(dir.path(), None) else { return };
    let made = done(&mut editor, &mut renderer, "obj.create", json!({ "kind": "Empty", "name": "Hills" }));
    let volume = made["obj"].clone();
    done(&mut editor, &mut renderer, "component.add", json!({ "obj": volume, "component": "voxel_volume" }));
    for (field, value) in [
        ("endless", json!(true)),
        ("generator", json!("Worlds/Hills.worldgen")),
        ("distance", json!(6000.0)),
        ("ring_size", json!(2.0)),
    ] {
        let args = json!({ "obj": volume, "component": "voxel_volume", "field": field, "value": value });
        done(&mut editor, &mut renderer, "field.set", args);
    }
    settle(&mut editor, &mut renderer);
    let whole = done(&mut editor, &mut renderer, "gpu_memory.get", json!({}));
    eprintln!("uncapped: {whole}");
    assert_eq!(whole["capped"], json!(false));
    // Nothing went to the computer's memory, and the meshes' space holds what the scene's meshes take, not its most.
    assert_eq!(whole["spilled"], json!(0), "{whole}");
    assert!(whole["meshes"].as_u64().unwrap() < 256 * MB, "{whole}");
    if !whole["cuts"].as_array().is_some_and(Vec::is_empty) {
        return eprintln!("skipping: other programs hold the GPU's memory, cut uncapped: {whole}");
    }
    done(&mut editor, &mut renderer, "save", json!({}));
    drop((editor, renderer));

    // Opened again, capped at what the rest took and half the voxel world's.
    let (held, voxels) = (whole["held"].as_u64().unwrap(), whole["voxel_world"].as_u64().unwrap());
    assert!(voxels > 256 * MB, "a voxel world worth cutting: {whole}");
    let cap = held - voxels / 2;
    let Some((mut renderer, mut editor)) = open(dir.path(), Some(cap)) else { return };
    settle(&mut editor, &mut renderer);
    let capped = done(&mut editor, &mut renderer, "gpu_memory.get", json!({}));
    eprintln!("capped at {} MB: {capped}", cap / MB);
    assert_eq!(capped["capped"], json!(true));
    assert!(capped["held"].as_u64().unwrap() <= cap, "{capped}");
    assert!(capped["voxel_world"].as_u64().unwrap() < voxels, "{capped}");
    let cuts = capped["cuts"].as_array().cloned().unwrap_or_default();
    assert!(cuts.first().is_some_and(|cut| cut.as_str().unwrap().contains("Voxel Volume")), "{capped}");
}
