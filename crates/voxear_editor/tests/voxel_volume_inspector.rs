//! A Voxel Volume's Inspector on a copy of Hello: the brush's tools along
//! the top of an endless volume's section, the picked tool's settings and
//! picture under them, and folded sections for the rest, each showing only
//! what applies. Skips itself without a GPU.

use std::{
    path::Path,
    sync::mpsc::TryRecvError,
    time::{Duration, Instant},
};

use serde_json::{Value, json};
use voxear_core::logging::LogCapture;
use voxear_editor::{Editor, link};
use voxear_engine::Project;
use voxear_render::{Renderer, RendererSettings};
use voxear_ui::{NodeId, Ui};

/// Tall, so the whole section shows.
const SIZE: (u32, u32) = (1280, 1600);
const PATIENCE: Duration = Duration::from_secs(120);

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

fn open(dir: &Path) -> Option<(Renderer, Editor)> {
    let mut renderer = match Renderer::new_offscreen(SIZE.0, SIZE.1, &RendererSettings::default()) {
        Ok(renderer) => renderer,
        Err(error) => {
            eprintln!("skipping: no usable GPU ({error:#})");
            return None;
        }
    };
    let project = Project::open(dir).unwrap();
    let mut editor = Editor::open_without_memory(project, &mut renderer, LogCapture::default()).unwrap();
    frames(&mut editor, &mut renderer, 2);
    Some((renderer, editor))
}

fn frames(editor: &mut Editor, renderer: &mut Renderer, count: u32) {
    for _ in 0..count {
        editor.update(renderer, SIZE, 1.0, 1.0 / 60.0).unwrap();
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

fn set(editor: &mut Editor, renderer: &mut Renderer, volume: &Value, field: &str, value: Value) {
    let args = json!({ "obj": volume, "component": "voxel_volume", "field": field, "value": value });
    done(editor, renderer, "field.set", args);
}

/// Writes what the renderer last drew to `name` in `VOXEAR_TEST_OUTPUT`, when set.
fn shot(renderer: &mut Renderer, name: &str) {
    let Ok(dir) = std::env::var("VOXEAR_TEST_OUTPUT") else { return };
    let (width, height, pixels) = renderer.read_pixels().unwrap();
    let file = std::fs::File::create(Path::new(&dir).join(name)).unwrap();
    let mut encoder = png::Encoder::new(file, width, height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.write_header().unwrap().write_image_data(&pixels).unwrap();
}

fn with_class(ui: &Ui, node: NodeId, class: &str, found: &mut Vec<NodeId>) {
    if ui.has_class(node, class) {
        found.push(node);
    }
    for child in ui.children(node) {
        with_class(ui, child, class, found);
    }
}

fn inspector(ui: &Ui) -> NodeId {
    ui.find(ui.root(), "inspector").expect("the Inspector")
}

/// The labels of the Inspector's rows that show.
fn row_labels(ui: &Ui) -> Vec<String> {
    let mut rows = Vec::new();
    with_class(ui, inspector(ui), "prop", &mut rows);
    rows.retain(|&row| ui.is_visible(row));
    rows.iter().filter_map(|&row| ui.children(row).first().map(|&label| ui.text(label))).collect()
}

/// An endless volume on a new Obj, selected, its brush set to Carve.
fn endless_volume(editor: &mut Editor, renderer: &mut Renderer) -> Value {
    let made = done(editor, renderer, "obj.create", json!({ "kind": "Empty", "name": "Voxels" }));
    let volume = made["obj"].clone();
    let entity = link::resolve_obj(&editor.game, &volume).unwrap();
    done(editor, renderer, "component.add", json!({ "obj": volume, "component": "voxel_volume" }));
    set(editor, renderer, &volume, "endless", json!(true));
    set(editor, renderer, &volume, "brush", json!("Carve"));
    editor.select(Some(entity));
    frames(editor, renderer, 3);
    volume
}

fn click(ui: &mut Ui, node: NodeId) {
    let [x, y, w, h] = ui.rect(node);
    ui.pointer_move(x + w / 2.0, y + h / 2.0);
    ui.pointer_button(true);
    ui.pointer_button(false);
}

/// The headings of the section's folded sections that show, and whether each is open.
fn sections(ui: &Ui) -> Vec<(String, bool)> {
    let mut foldouts = Vec::new();
    with_class(ui, inspector(ui), "attr-foldout", &mut foldouts);
    foldouts.retain(|&foldout| ui.is_visible(foldout));
    let title = |foldout: NodeId| {
        let mut titles = Vec::new();
        with_class(ui, ui.foldout_header(foldout).unwrap(), "foldout-title", &mut titles);
        ui.text(titles[0])
    };
    foldouts.into_iter().map(|foldout| (title(foldout), ui.is_open(foldout))).collect()
}

fn brush(editor: &mut Editor, renderer: &mut Renderer, volume: &Value) -> String {
    let shown = done(editor, renderer, "obj.get", json!({ "obj": volume }));
    let components = shown["components"].as_array().unwrap();
    let found = components.iter().find(|c| c["component"] == "voxel_volume").unwrap();
    let fields = found["fields"].as_array().unwrap();
    fields.iter().find(|f| f["field"] == "brush").unwrap()["value"].as_str().unwrap().to_string()
}

#[test]
fn an_endless_voxel_volumes_inspector_shows_its_brush_and_its_settings() {
    let dir = hello_copy();
    let Some((mut renderer, mut editor)) = open(dir.path()) else { return };
    let volume = endless_volume(&mut editor, &mut renderer);
    shot(&mut renderer, "volume-carve.png");
    // The brush's tools, Off first, the one picked named; Carve's settings under them, no Brush row.
    let mut strips = Vec::new();
    with_class(&editor.ui, inspector(&editor.ui), "voxel-tools", &mut strips);
    let tools = editor.ui.children(strips[0]);
    assert_eq!(tools.len(), 10, "Off and nine tools");
    assert_eq!(editor.ui.segment(strips[0]), 1, "Carve picked");
    let labels = row_labels(&editor.ui);
    assert!(!labels.contains(&"Brush".to_string()), "{labels:?}");
    for wanted in ["Size", "Ground", "Tint", "Voxels a Metre", "Reach", "Distance", "Generator", "Own Ground"] {
        assert!(labels.iter().any(|label| label == wanted), "{wanted} shows: {labels:?}");
    }
    let shown = sections(&editor.ui);
    let names: Vec<&str> = shown.iter().map(|(name, _)| name.as_str()).collect();
    assert_eq!(
        names,
        [
            "Size and Voxels",
            "Seen Far Off",
            "Ground",
            "Finish",
            "Trees",
            "Crops and Cover",
            "Floating Rocks",
            "Building",
            "Mobs"
        ],
        "no water without a generator, no stamps while endless"
    );
    assert!(shown[0].1 && shown[2].1 && !shown[3].1 && !shown[4].1 && !shown[8].1, "what grows starts folded: {shown:?}");
    // A click on Box picks it, as the brush's field reads, and its settings show.
    click(&mut editor.ui, tools[3]);
    frames(&mut editor, &mut renderer, 3);
    assert_eq!(brush(&mut editor, &mut renderer, &volume), "Box");
    let labels = row_labels(&editor.ui);
    for wanted in ["Height", "Clear", "Turn", "Snap", "Tint"] {
        assert!(labels.iter().any(|label| label == wanted), "{wanted} shows for a box: {labels:?}");
    }
    shot(&mut renderer, "volume-box.png");
    // A tool picked from outside shows in the strip, and every brush field is named whatever is picked.
    set(&mut editor, &mut renderer, &volume, "brush", json!("Print"));
    set(&mut editor, &mut renderer, &volume, "brush_size", json!(2.0));
    frames(&mut editor, &mut renderer, 2);
    let mut strips = Vec::new();
    with_class(&editor.ui, inspector(&editor.ui), "voxel-tools", &mut strips);
    assert_eq!(editor.ui.segment(strips[0]), 9, "Print picked");
    shot(&mut renderer, "volume-print.png");
    // With a generator, its rows and its water show.
    set(&mut editor, &mut renderer, &volume, "brush", json!("Carve"));
    set(&mut editor, &mut renderer, &volume, "generator", json!("Worlds/Hills.worldgen"));
    frames(&mut editor, &mut renderer, 2);
    let labels = row_labels(&editor.ui);
    assert!(labels.iter().any(|label| label == "Floor") && labels.iter().any(|label| label == "Offset"), "{labels:?}");
    assert!(sections(&editor.ui).iter().any(|(name, _)| name == "Water and Sea"));
    shot(&mut renderer, "volume-generator.png");
    // Not endless: no brush, and its stamps.
    set(&mut editor, &mut renderer, &volume, "endless", json!(false));
    frames(&mut editor, &mut renderer, 2);
    let mut strips = Vec::new();
    with_class(&editor.ui, inspector(&editor.ui), "voxel-tools", &mut strips);
    assert!(strips.is_empty(), "no brush on a volume that ends");
    let names: Vec<String> = sections(&editor.ui).into_iter().map(|(name, _)| name).collect();
    assert_eq!(names, ["Size and Voxels", "Ground", "Finish", "Stamps"]);
    shot(&mut renderer, "volume-bounded.png");
    // A finish given by `vox editor call`, its rows set by their keys: polished grass, as the scene then writes it.
    set(&mut editor, &mut renderer, &volume, "add_finish", json!("Grass"));
    set(&mut editor, &mut renderer, &volume, "finish_roughness", json!(0.2));
    frames(&mut editor, &mut renderer, 2);
    let labels = row_labels(&editor.ui);
    let shown = |row: &&str| labels.iter().any(|label| label == row);
    assert!(["Shines", "Roughness", "Reflectivity"].iter().all(shown), "{labels:?}");
    let read = done(&mut editor, &mut renderer, "obj.get", json!({ "obj": volume })).to_string();
    assert!(read.contains("\"finish_roughness\"") && read.contains("0.2"), "{read}");
}
