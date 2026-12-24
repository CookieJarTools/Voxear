//! The editor driven through its link, as `vox editor call` and `vox mcp`
//! drive it: a headless editor on a copy of Hello, given calls over the
//! socket from another thread, or from the test itself, while the test runs
//! the editor's frames. Skips itself without a GPU.

use std::{
    path::Path,
    sync::mpsc::TryRecvError,
    time::{Duration, Instant},
};

use serde_json::{Value, json};
use voxear_core::{logging::LogCapture, math::Vec3};
use voxear_editor::{Editor, link};
use voxear_engine::{
    Project,
    local_link::{Answer, ErrorKind, LinkClient},
};
use voxear_render::{Renderer, RendererSettings};

const SIZE: (u32, u32) = (1280, 800);
/// The longest a test waits on the editor.
const PATIENCE: Duration = Duration::from_secs(120);

/// A copy of the Hello sample, without its scripts: the editor would build
/// them in the background, and a build outlives the test and its copy.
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
    let dir = tempfile::tempdir().unwrap();
    copy(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../samples/Hello"), dir.path());
    let file = dir.path().join("voxear.toml");
    let project = std::fs::read_to_string(&file).unwrap();
    std::fs::write(&file, project.lines().filter(|line| !line.starts_with("scripts")).collect::<Vec<_>>().join("\n"))
        .unwrap();
    dir
}

/// Every line logged in this test program, which every editor's Console
/// here shows: one subscriber for all, as a subscriber set for one thread
/// can miss lines another test's thread met first.
fn shared_log() -> LogCapture {
    static LOG: std::sync::OnceLock<LogCapture> = std::sync::OnceLock::new();
    LOG.get_or_init(|| {
        let log = LogCapture::default();
        let _ = tracing::subscriber::set_global_default(voxear_core::logging::capturing_only(log.clone()));
        log
    })
    .clone()
}

/// The editor open on `dir`, a frame in, or `None` without a GPU.
fn open(dir: &Path) -> Option<(Renderer, Editor)> {
    open_logging(dir, shared_log())
}

/// The same, its Console showing what is put in `log`.
fn open_logging(dir: &Path, log: LogCapture) -> Option<(Renderer, Editor)> {
    let mut renderer = match Renderer::new_offscreen(SIZE.0, SIZE.1, &RendererSettings::default()) {
        Ok(renderer) => renderer,
        Err(error) => {
            eprintln!("skipping: no usable GPU ({error:#})");
            return None;
        }
    };
    let project = Project::open(dir).unwrap();
    let mut editor = Editor::open_without_memory(project, &mut renderer, log).unwrap();
    frames(&mut editor, &mut renderer, 2);
    Some((renderer, editor))
}

fn frames(editor: &mut Editor, renderer: &mut Renderer, count: u32) {
    for _ in 0..count {
        editor.update(renderer, SIZE, 1.0, 1.0 / 60.0).unwrap();
    }
}

/// A call made from the test, answered once frames have run it.
fn ask(editor: &mut Editor, renderer: &mut Renderer, call: &str, args: Value) -> Answer {
    let answer = editor.call(call, args);
    let began = Instant::now();
    loop {
        frames(editor, renderer, 1);
        match answer.try_recv() {
            Ok(answered) => return answered,
            Err(TryRecvError::Empty) => assert!(began.elapsed() < PATIENCE, "{call} was not answered"),
            Err(TryRecvError::Disconnected) => panic!("{call} was dropped"),
        }
    }
}

/// [`ask`], the call expected to be done.
fn done(editor: &mut Editor, renderer: &mut Renderer, call: &str, args: Value) -> Value {
    ask(editor, renderer, call, args).unwrap_or_else(|error| panic!("{call}: {error}"))
}

/// Runs the editor's frames while `tool` talks to it over the socket from
/// a thread of its own, as another program would, and returns what it
/// returned.
fn over_the_link<T: Send + 'static>(
    editor: &mut Editor,
    renderer: &mut Renderer,
    root: &Path,
    tool: impl FnOnce(LinkClient) -> T + Send + 'static,
) -> T {
    editor.serve_link(true).unwrap();
    let folder = link::link_folder(root);
    let talking = std::thread::spawn(move || tool(LinkClient::connect(&folder, link::LINK_FILE).unwrap()));
    let began = Instant::now();
    while !talking.is_finished() {
        frames(editor, renderer, 1);
        assert!(began.elapsed() < PATIENCE, "the tool did not finish");
    }
    talking.join().unwrap()
}

/// A call over the link, expected to be done.
fn call(client: &mut LinkClient, name: &str, args: Value) -> Value {
    client.call(name, args).unwrap().unwrap_or_else(|error| panic!("{name}: {error}"))
}

/// A component's field as `obj.get` shows it.
fn field<'a>(obj: &'a Value, component: &str, name: &str) -> &'a Value {
    let components = obj["components"].as_array().unwrap();
    let found = components.iter().find(|c| c["component"] == component).unwrap_or_else(|| panic!("no {component}"));
    let fields = found["fields"].as_array().unwrap();
    fields.iter().find(|f| f["field"] == name).unwrap_or_else(|| panic!("{component} has no {name}: {fields:?}"))
}

#[test]
fn a_tool_makes_an_obj_sets_a_field_undoes_saves_and_captures() {
    let dir = hello_copy();
    let Some((mut renderer, mut editor)) = open(dir.path()) else { return };
    let capture = dir.path().join("Lamp.png");
    let shot = capture.clone();
    let (lamp, before_undo, after_undo, saved, pictured, logged) =
        over_the_link(&mut editor, &mut renderer, dir.path(), move |mut client| {
            let state = call(&mut client, "editor.state", json!({}));
            assert_eq!(state["playing"], false);
            let made = call(
                &mut client,
                "obj.create",
                json!({ "kind": "Point Light", "name": "Lamp", "position": [0.0, 3.0, 0.0] }),
            );
            let lamp = made["obj"].clone();
            let set = call(&mut client, "field.set", json!({ "obj": lamp, "component": "light", "field": "intensity", "value": 7.5 }));
            assert_eq!(set["changed"], true);
            let before_undo = call(&mut client, "obj.get", json!({ "obj": lamp }));
            call(&mut client, "undo", json!({}));
            let after_undo = call(&mut client, "obj.get", json!({ "obj": lamp }));
            call(&mut client, "redo", json!({}));
            let saved = call(&mut client, "save", json!({}));
            let pictured = call(&mut client, "capture", json!({ "view": "scene", "path": shot.display().to_string() }));
            let logged = call(&mut client, "console.read", json!({ "level": "info", "limit": 10000 }));
            (lamp, before_undo, after_undo, saved, pictured, logged)
        });
    assert_eq!(before_undo["name"], "Lamp");
    assert_eq!(before_undo["position"], json!([0.0, 3.0, 0.0]));
    assert_eq!(field(&before_undo, "light", "intensity")["value"], 7.5);
    assert_ne!(field(&after_undo, "light", "intensity")["value"], 7.5, "undo took the change back");
    // The Obj is named the same through undo and redo.
    assert!(link::resolve_obj(&editor.game, &lamp).is_ok());

    let written = saved["saved"].as_array().unwrap();
    assert!(!written.is_empty(), "nothing was saved");
    let scene = std::fs::read_to_string(dir.path().join(written[0].as_str().unwrap())).unwrap();
    assert!(scene.contains("name = \"Lamp\""), "the saved scene has the Lamp:\n{scene}");
    assert!(scene.contains("intensity = 7.5"), "and its intensity:\n{scene}");
    assert!(!editor.has_unsaved_changes());

    assert!(pictured["width"].as_u64().unwrap() > 16 && pictured["height"].as_u64().unwrap() > 16);
    let picture = image::open(&capture).unwrap().to_rgba8();
    assert!(picture.pixels().any(|p| p.0[..3] != picture.get_pixel(0, 0).0[..3]), "the capture is one colour");

    let lines = logged["lines"].as_array().unwrap();
    let made = |line: &&Value| line["message"].as_str().is_some_and(|m| m.contains("[Tools] obj.create") && m.contains("Lamp"));
    assert!(lines.iter().any(|line| made(&line)), "the Console has no line for the Lamp made");
}

#[test]
fn a_call_without_the_secret_is_refused_and_changes_nothing() {
    use std::io::{BufRead, BufReader, Write};
    let dir = hello_copy();
    let Some((mut renderer, mut editor)) = open(dir.path()) else { return };
    editor.serve_link(true).unwrap();
    let before = done(&mut editor, &mut renderer, "objs.list", json!({}))["objs"].as_array().unwrap().len();
    let file = link::link_folder(dir.path()).join(link::LINK_FILE);
    let about: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
    let address: std::net::SocketAddr = about["address"].as_str().unwrap().parse().unwrap();
    assert!(address.ip().is_loopback(), "the link listens beyond this computer");
    let talking = std::thread::spawn(move || {
        let mut stream = std::net::TcpStream::connect(address).unwrap();
        writeln!(stream, "a guess").unwrap();
        let mut reply = String::new();
        BufReader::new(stream.try_clone().unwrap()).read_line(&mut reply).unwrap();
        let _ = writeln!(stream, "{}", json!({ "jsonrpc": "2.0", "id": 1, "method": "obj.create", "params": { "kind": "Cube" } }));
        reply
    });
    while !talking.is_finished() {
        frames(&mut editor, &mut renderer, 1);
    }
    let reply: Value = serde_json::from_str(&talking.join().unwrap()).unwrap();
    assert_eq!(reply["error"]["data"]["kind"], "not_allowed");
    frames(&mut editor, &mut renderer, 5);
    let after = done(&mut editor, &mut renderer, "objs.list", json!({}))["objs"].as_array().unwrap().len();
    assert_eq!(before, after, "a call without the secret made an Obj");
}

#[test]
fn a_batch_is_one_step_to_undo() {
    let dir = hello_copy();
    let Some((mut renderer, mut editor)) = open(dir.path()) else { return };
    let objs = |editor: &mut Editor, renderer: &mut Renderer| {
        done(editor, renderer, "objs.list", json!({}))["objs"].as_array().unwrap().len()
    };
    let before = objs(&mut editor, &mut renderer);
    let batch = done(
        &mut editor,
        &mut renderer,
        "batch",
        json!({ "calls": [
            { "call": "obj.create", "args": { "kind": "Cube", "name": "A" } },
            { "call": "obj.create", "args": { "kind": "Sphere", "name": "B" } },
        ] }),
    );
    assert_eq!(batch["results"].as_array().unwrap().len(), 2, "{batch}");
    assert_eq!(objs(&mut editor, &mut renderer), before + 2);
    let undone = done(&mut editor, &mut renderer, "undo", json!({}));
    assert_eq!(undone["undone"], true);
    assert_eq!(objs(&mut editor, &mut renderer), before, "one undo took the whole batch back");
}

#[test]
fn calls_are_refused_with_a_reason_a_tool_can_read() {
    let dir = hello_copy();
    let Some((mut renderer, mut editor)) = open(dir.path()) else { return };
    let kind = |answer: Answer| answer.unwrap_err().kind;
    assert_eq!(kind(ask(&mut editor, &mut renderer, "obj.fly", json!({}))), ErrorKind::NoSuchCall);
    assert_eq!(kind(ask(&mut editor, &mut renderer, "obj.get", json!({}))), ErrorKind::BadArguments);
    let missing = json!({ "obj": { "scene": "00000000000000000000000000000001", "path": "99" } });
    assert_eq!(kind(ask(&mut editor, &mut renderer, "obj.get", missing)), ErrorKind::NoSuchObj);
    let made = done(&mut editor, &mut renderer, "obj.create", json!({ "kind": "Point Light" }));
    let light = json!({ "obj": made["obj"], "component": "light", "field": "intensity", "value": "bright" });
    assert_eq!(kind(ask(&mut editor, &mut renderer, "field.set", light)), ErrorKind::WrongValue);
    let unknown = json!({ "obj": made["obj"], "component": "light", "field": "glow", "value": 1 });
    assert_eq!(kind(ask(&mut editor, &mut renderer, "field.set", unknown)), ErrorKind::NoSuchField);
    let state = done(&mut editor, &mut renderer, "editor.state", json!({}));
    assert!(state["dotnet_started"].is_boolean(), "a debugger reads whether it can attach yet: {state}");
    let level = state["level"].clone();
    let open = json!({ "level": { "path": level } });
    assert_eq!(kind(ask(&mut editor, &mut renderer, "level.open", open)), ErrorKind::UnsavedConflict);

    // The person may let tools only read; a tool cannot give itself leave back.
    done(&mut editor, &mut renderer, "settings.set", json!({ "key": "tools_may_change", "value": false }));
    assert_eq!(kind(ask(&mut editor, &mut renderer, "obj.create", json!({ "kind": "Cube" }))), ErrorKind::NotAllowed);
    let back = json!({ "key": "tools_may_change", "value": true });
    assert_eq!(kind(ask(&mut editor, &mut renderer, "settings.set", back)), ErrorKind::NotAllowed);
    assert!(done(&mut editor, &mut renderer, "obj.get", json!({ "obj": made["obj"] }))["name"].is_string(), "reads still work");
}

#[test]
fn a_tool_reads_the_profilers_frames_with_its_panel_hidden() {
    let dir = hello_copy();
    let Some((mut renderer, mut editor)) = open(dir.path()) else { return };
    // The first read starts frames being sampled; later reads take those from where the last stopped.
    let first = done(&mut editor, &mut renderer, "profiler.frames", json!({}));
    let mut next = first["next"].as_u64().unwrap();
    let mut taken: Vec<Value> = Vec::new();
    while taken.len() < 3 {
        frames(&mut editor, &mut renderer, 2);
        let read = done(&mut editor, &mut renderer, "profiler.frames", json!({ "after": next }));
        assert!(read["next"].as_u64().unwrap() > next);
        next = read["next"].as_u64().unwrap();
        taken.extend(read["frames"].as_array().unwrap().iter().cloned());
    }
    let numbers: Vec<u64> = taken.iter().map(|f| f["frame"].as_u64().unwrap()).collect();
    assert!(numbers.windows(2).all(|pair| pair[0] < pair[1]), "each frame once, in order: {numbers:?}");
    let frame = taken.last().unwrap();
    let names: Vec<&str> = frame["samples"].as_array().unwrap().iter().map(|s| s["name"].as_str().unwrap()).collect();
    assert!(names.contains(&"Render"), "the editor's own stages are sampled: {names:?}");
    assert!(frame["samples"][0]["depth"] == 0 && frame["cpu_ms"].as_f64().unwrap() > 0.0);
    assert!(!frame["gpu"].as_array().unwrap().is_empty(), "the GPU's passes come with each frame");
    let limited = done(&mut editor, &mut renderer, "profiler.frames", json!({ "limit": 1 }));
    assert_eq!(limited["frames"].as_array().unwrap().len(), 1);
    // The room every mesh shares, with each frame and by a call of its own.
    assert!(frame["mesh_pool"]["model_vertices"].as_u64().unwrap() > 0, "{}", frame["mesh_pool"]);
    let pool = done(&mut editor, &mut renderer, "mesh_pool.get", json!({}));
    let capacity = pool["vertex_capacity"].as_u64().unwrap();
    assert!(pool["free_vertices"].as_u64().unwrap() <= capacity && pool["lighting_share"] == 75, "{pool}");
    // The crowd, its distances and counts, and how parts were posed.
    let crowds = done(&mut editor, &mut renderer, "crowds.get", json!({}));
    assert!(crowds["enabled"] == true && crowds["near"] == 40.0 && crowds["records_beyond"] == 250.0, "{crowds}");
    assert!(crowds["counts"]["records"] == 0 && crowds["posed"]["at_rest"] == 0, "{crowds}");
}

#[test]
fn a_tool_reads_what_plants_cost_and_sets_every_foliage_at_once() {
    let dir = hello_copy();
    let Some((mut renderer, mut editor)) = open(dir.path()) else { return };
    let made = |editor: &mut Editor, renderer: &mut Renderer, name: &str| {
        let obj = done(editor, renderer, "obj.create", json!({ "kind": "Empty", "name": name, "position": [0, 0, 0] }));
        done(editor, renderer, "component.add", json!({ "obj": obj["obj"], "component": "foliage" }));
        obj["obj"].clone()
    };
    let (meadow, wood) = (made(&mut editor, &mut renderer, "Meadow"), made(&mut editor, &mut renderer, "Wood"));
    frames(&mut editor, &mut renderer, 6);
    let stats = done(&mut editor, &mut renderer, "foliage.stats", json!({}));
    assert!(stats["foliages"].as_u64().unwrap() >= 2 && stats["plants"].as_u64().unwrap() > 0, "{stats}");
    assert!(stats["capacity"].as_u64().unwrap() >= 65_536 && stats["lods"].as_array().unwrap().len() == 6, "{stats}");
    assert!(stats["gather_ms"].as_f64().is_some() && stats["passes"].is_array(), "{stats}");
    assert!(stats["voxel_impostors"].is_u64() && stats["motion"]["shadow_budget"] == 4096, "{stats}");

    // Every Foliage at once, as one step to undo each.
    let set = done(&mut editor, &mut renderer, "foliage.set", json!({ "draw_distance": 7.0, "shadow_distance": 0.0 }));
    assert_eq!(set["changed"].as_array().unwrap().len(), 2, "{set}");
    let all = set["foliages"].as_array().unwrap();
    assert!(all.iter().all(|foliage| foliage["draw_distance"] == 7.0 && foliage["shadow_distance"] == 0.0), "{set}");
    // One Obj's alone, its impostors from a distance; and how every plant moves.
    let args =
        json!({ "obj": wood, "impostors": "from", "impostor_distance": 30.0, "wind": 1.5, "interaction": false });
    let set = done(&mut editor, &mut renderer, "foliage.set", args);
    assert_eq!(set["changed"], json!([wood]), "{set}");
    let wood_now = set["foliages"].as_array().unwrap().iter().find(|f| f["obj"] == wood).unwrap().clone();
    let meadow_now = set["foliages"].as_array().unwrap().iter().find(|f| f["obj"] == meadow).unwrap().clone();
    assert_eq!((wood_now["impostors"].as_str(), wood_now["impostor_distance"].as_f64()), (Some("from"), Some(30.0)));
    assert_eq!(meadow_now["impostors"], "auto", "the other Foliage is as it was");
    assert_eq!((set["motion"]["wind"].as_f64(), set["motion"]["interaction"].as_bool()), (Some(1.5), Some(false)));
    // Plants of cubes as their cubes far off, one step to undo, and how many plants cast shadows.
    let args = json!({ "obj": wood, "voxel_impostors": false, "shadow_budget": 900 });
    let set = done(&mut editor, &mut renderer, "foliage.set", args);
    let wood_now = set["foliages"].as_array().unwrap().iter().find(|f| f["obj"] == wood).unwrap().clone();
    let (voxels, budget) = (wood_now["voxel_impostors"].as_bool(), set["motion"]["shadow_budget"].as_u64());
    assert_eq!((voxels, budget), (Some(false), Some(900)), "{set}");
    done(&mut editor, &mut renderer, "undo", json!({}));
    done(&mut editor, &mut renderer, "undo", json!({}));
    let back = done(&mut editor, &mut renderer, "foliage.set", json!({}));
    assert_eq!(back["changed"], json!([]), "nothing given, nothing changed");
    let wood_back = back["foliages"].as_array().unwrap().iter().find(|f| f["obj"] == wood).unwrap().clone();
    assert_eq!(wood_back["impostors"], "auto", "undone: {back}");

    let wrong = ask(&mut editor, &mut renderer, "foliage.set", json!({ "draw_distance": -1.0 }));
    assert_eq!(wrong.unwrap_err().kind, ErrorKind::BadArguments);
    let none = ask(&mut editor, &mut renderer, "foliage.set", json!({ "impostors": "sometimes" }));
    assert_eq!(none.unwrap_err().kind, ErrorKind::BadArguments);
}

#[test]
fn a_folder_setting_is_set_by_its_path_and_listed_with_it() {
    let dir = hello_copy();
    let Some((mut renderer, mut editor)) = open(dir.path()) else { return };
    let folder = dir.path().join("Models").display().to_string();
    let set = json!({ "key": "fab_downloads", "value": folder });
    assert_eq!(done(&mut editor, &mut renderer, "settings.set", set)["value"], folder.as_str());
    let listed = done(&mut editor, &mut renderer, "settings.get", json!({}));
    let watched = listed["settings"].as_array().unwrap().iter().find(|s| s["key"] == "fab_downloads").unwrap().clone();
    assert_eq!((watched["type"].as_str(), watched["value"].as_str()), (Some("folder"), Some(folder.as_str())));
    let missing = json!({ "key": "fab_downloads", "value": dir.path().join("Nowhere").display().to_string() });
    assert_eq!(ask(&mut editor, &mut renderer, "settings.set", missing).unwrap_err().kind, ErrorKind::WrongValue);
    let cleared = done(&mut editor, &mut renderer, "settings.set", json!({ "key": "fab_downloads", "value": null }));
    assert_eq!(cleared["value"], Value::Null, "null watches nothing");
}

#[test]
fn a_tool_lists_every_setting_with_its_tooltip_type_and_range_and_sets_any_by_key() {
    let dir = hello_copy();
    let Some((mut renderer, mut editor)) = open(dir.path()) else { return };
    // Project Settings: every category, and each setting where it shows, what it does and what it may be.
    let listed = done(&mut editor, &mut renderer, "project_settings.get", json!({}));
    let categories: Vec<&str> =
        listed["categories"].as_array().unwrap().iter().map(|c| c["name"].as_str().unwrap()).collect();
    assert!(categories.contains(&"Physics") && categories.contains(&"Time"), "{categories:?}");
    let settings = listed["settings"].as_array().unwrap();
    assert!(settings.len() > 60, "{} settings", settings.len());
    for setting in settings {
        assert!(setting["tooltip"].as_str().is_some_and(|tip| tip.len() > 20), "{setting}");
        assert!(setting["category"].is_string() && setting["section"].is_string() && setting["label"].is_string());
    }
    let ticks = settings.iter().find(|s| s["key"] == "network.tick_rate").unwrap();
    assert_eq!(
        (
            ticks["type"].as_str(),
            ticks["value"].as_f64(),
            ticks["min"].as_f64(),
            ticks["max"].as_f64(),
            ticks["whole"].as_bool()
        ),
        (Some("number"), Some(60.0), Some(10.0), Some(240.0), Some(true)),
        "{ticks}"
    );
    let mode = settings.iter().find(|s| s["key"] == "audio.reverb_mode").unwrap();
    assert_eq!((mode["value"].as_str(), mode["options"][1].as_str()), (Some("Parametric"), Some("Convolution")));
    // Only a category's, or those a search finds.
    let time = done(&mut editor, &mut renderer, "project_settings.get", json!({ "category": "time" }));
    let keys: Vec<&str> = time["settings"].as_array().unwrap().iter().map(|s| s["key"].as_str().unwrap()).collect();
    assert_eq!(keys, ["time.fixed_step", "time.max_step", "time.time_scale", "time.max_fixed_steps"]);
    let found = done(&mut editor, &mut renderer, "project_settings.get", json!({ "search": "gravity" }));
    assert_eq!(found["settings"].as_array().unwrap().len(), 2);

    // Any of them set by key: a choice by its label or word, a vector, an asset by its path, null for the default.
    let set = |editor: &mut Editor, renderer: &mut Renderer, key: &str, value: Value| {
        done(editor, renderer, "project.set", json!({ "key": key, "value": value }))["value"].clone()
    };
    assert_eq!(set(&mut editor, &mut renderer, "audio.reverb_mode", json!("convolution")), "Convolution");
    assert_eq!(set(&mut editor, &mut renderer, "physics.gravity", json!([0.0, -1.62, 0.0])), json!([0.0, -1.62, 0.0]));
    assert_eq!(set(&mut editor, &mut renderer, "network.authority", json!("Shared")), "Shared");
    assert_eq!(set(&mut editor, &mut renderer, "time.fixed_step", json!(0.01)), json!(0.01));
    assert_eq!(set(&mut editor, &mut renderer, "world.quality", json!("Low")), "Low");
    // What the engine had only in code or the environment: the time scale, vsync, HDR, the input's tuning, voices.
    assert_eq!(set(&mut editor, &mut renderer, "time.time_scale", json!(0.5)), json!(0.5));
    assert_eq!(set(&mut editor, &mut renderer, "graphics.vsync", json!(false)), json!(false));
    assert_eq!(set(&mut editor, &mut renderer, "graphics.hdr", json!("scrgb")), "scRGB");
    assert_eq!(set(&mut editor, &mut renderer, "input.stick_dead_zone", json!([0.2, 0.9])), json!([0.2, 0.9]));
    assert_eq!(set(&mut editor, &mut renderer, "audio.voices", json!(64)), json!(64));
    assert_eq!(voxear_input::input_defaults().1, (0.2, 0.9), "put into effect at once");
    assert_eq!(
        set(&mut editor, &mut renderer, "localization.languages", json!(["en", "French"])),
        json!(["English", "French"])
    );
    // How plants move, put into effect at once.
    assert_eq!(set(&mut editor, &mut renderer, "foliage.wind", json!(1.5)), json!(1.5));
    assert_eq!(set(&mut editor, &mut renderer, "foliage.interaction", json!(false)), json!(false));
    let motion = editor.game.engine.world.resource::<voxear_render::FoliageMotion>().copied().unwrap();
    assert_eq!((motion.wind, motion.interaction), (1.5, false));
    let file = Project::open(dir.path()).unwrap().file;
    assert_eq!((file.physics.gravity, file.time.fixed_step), ([0.0, -1.62, 0.0], 0.01));
    assert_eq!((file.time.time_scale, file.graphics.vsync, file.audio.voices), (0.5, false, 64));
    assert_eq!(file.graphics.hdr, voxear_engine::HdrName::ScRgb);
    assert_eq!((file.foliage.wind, file.foliage.bend), (1.5, 1.0));
    assert_eq!(file.localization.languages, ["en", "fr"], "kept by their codes");
    assert_eq!(file.network.authority, voxear_engine::net::NetAuthority::Shared);
    let text = std::fs::read_to_string(dir.path().join("voxear.toml")).unwrap();
    assert!(text.contains("reverb_mode = \"convolution\"") && text.contains("gravity = [0.0, -1.62, 0.0]"), "{text}");
    assert_eq!(set(&mut editor, &mut renderer, "audio.reverb_mode", Value::Null), "Parametric", "null: the default");
    let text = std::fs::read_to_string(dir.path().join("voxear.toml")).unwrap();
    assert!(!text.contains("reverb_mode"), "and the file says nothing of it: {text}");
    let wrong = |key: &str, value: Value| json!({ "key": key, "value": value });
    let refused = ask(&mut editor, &mut renderer, "project.set", wrong("network.tick_rate", json!(5000))).unwrap_err();
    assert!(refused.kind == ErrorKind::WrongValue && refused.message.contains("from 10 to 240"), "{}", refused.message);
    let refused =
        ask(&mut editor, &mut renderer, "project.set", wrong("audio.reverb_mode", json!("Echo"))).unwrap_err();
    assert!(refused.message.contains("Parametric, Convolution"), "says what it may be: {}", refused.message);
    assert_eq!(
        ask(&mut editor, &mut renderer, "project.set", wrong("audio.nonsense", json!(1))).unwrap_err().kind,
        ErrorKind::BadArguments
    );

    // Preferences, alike.
    let listed = done(&mut editor, &mut renderer, "settings.get", json!({ "category": "Play Mode" }));
    let play = listed["settings"].as_array().unwrap();
    let players = play.iter().find(|s| s["key"] == "test_players").unwrap();
    assert_eq!((players["section"].as_str(), players["max"].as_f64()), (Some("Networked Play"), Some(7.0)));
    assert!(players["tooltip"].as_str().unwrap().contains("networked Play"));
    let network = done(&mut editor, &mut renderer, "settings.set", json!({ "key": "test_network", "value": "bad" }));
    assert_eq!(network["value"], "Bad");
    assert_eq!(editor.settings().test_network, voxear_editor::TestNetwork::Bad);

    // Shown in its window, scrolled to.
    done(&mut editor, &mut renderer, "settings.show", json!({ "key": "physics.gravity" }));
    frames(&mut editor, &mut renderer, 3);
    let title = editor.ui.find(editor.ui.root(), "project-settings-title").unwrap();
    assert_eq!(editor.ui.text(title), "Physics");
    assert_eq!(
        ask(&mut editor, &mut renderer, "settings.show", json!({ "key": "nothing" })).unwrap_err().kind,
        ErrorKind::BadArguments
    );
}

#[test]
fn a_setting_is_found_by_what_it_does_anywhere_and_opened_where_it_is() {
    let dir = hello_copy();
    let Some((mut renderer, mut editor)) = open(dir.path()) else { return };
    let find = |editor: &mut Editor, renderer: &mut Renderer, query: &str| -> Vec<Value> {
        done(editor, renderer, "settings.find", json!({ "query": query }))["found"].as_array().unwrap().clone()
    };
    // By a word that means the same: jaggies are anti-aliasing, in the Lighting panel.
    let jaggies = find(&mut editor, &mut renderer, "jaggies");
    assert_eq!(jaggies[0]["key"], "lighting:post.anti_aliasing.mode", "{jaggies:?}");
    assert_eq!(jaggies[0]["where"], "Lighting · Quality");
    // By the words of a tooltip, in Project Settings, the line that matched given and its words.
    let drift = find(&mut editor, &mut renderer, "worn stick drifting");
    assert_eq!(drift[0]["key"], "input.stick_dead_zone", "{drift:?}");
    assert!(drift[0]["line"].as_str().unwrap().contains("worn stick"), "{drift:?}");
    assert!(drift[0]["matched"].as_array().unwrap().contains(&json!("drifting")));
    // Preferences and a component's field on an Obj of the level are found too.
    let keys = |found: &[Value]| found.iter().map(|f| f["key"].as_str().unwrap().to_string()).collect::<Vec<_>>();
    assert!(keys(&find(&mut editor, &mut renderer, "fly speed")).iter().any(|k| !k.contains(':')), "Preferences'");
    let range = find(&mut editor, &mut renderer, "intensity");
    let light = range.iter().find(|f| f["key"].as_str().unwrap().starts_with("component:")).expect("a light's field");
    // One hidden for now says what turns it on.
    let upscaler = find(&mut editor, &mut renderer, "upscaler");
    let hidden = upscaler.iter().find(|f| f["key"] == "lighting:post.anti_aliasing.upscaler").unwrap();
    assert!(hidden["hidden"].as_str().unwrap().starts_with("Shown with Anti-aliasing"), "{hidden}");

    // Picking one opens it where it is, scrolled to and marked.
    done(&mut editor, &mut renderer, "settings.show", json!({ "key": "lighting:post.anti_aliasing.mode" }));
    frames(&mut editor, &mut renderer, 4);
    let (_, lit) = editor.found_rows();
    assert!(lit.is_some_and(|row| editor.ui.has_class(row, "found")), "the Lighting panel's row is marked");
    let key = light["key"].as_str().unwrap().to_string();
    done(&mut editor, &mut renderer, "settings.show", json!({ "key": key }));
    frames(&mut editor, &mut renderer, 4);
    let bits: u64 = key.split(':').nth(1).unwrap().parse().unwrap();
    assert_eq!(editor.selected().map(voxear_ecs::Entity::to_bits), Some(bits), "what it belongs to is selected");
    let (row, _) = editor.found_rows();
    assert!(row.is_some_and(|row| editor.ui.has_class(row, "found")), "the Inspector's row is marked");
    assert!(ask(&mut editor, &mut renderer, "settings.show", json!({ "key": "lighting:nonsense" })).is_err());
}

#[test]
fn a_tool_switches_an_inspector_to_debug_and_reads_what_it_shows() {
    let dir = hello_copy();
    let Some((mut renderer, mut editor)) = open(dir.path()) else { return };
    let mode = done(&mut editor, &mut renderer, "inspector.mode", json!({ "mode": "debug" }));
    assert_eq!(mode, json!({ "inspector": 1, "mode": "Debug" }));
    assert!(ask(&mut editor, &mut renderer, "inspector.mode", json!({ "inspector": 5 })).is_err(), "only one");
    let objs = done(&mut editor, &mut renderer, "objs.list", json!({}));
    let spinner = objs["objs"].as_array().unwrap().iter().find(|o| o["name"] == "Spinner A").unwrap()["obj"].clone();
    let rows = done(&mut editor, &mut renderer, "inspector.debug", json!({ "obj": spinner }))["rows"].clone();
    let rows = rows.as_array().unwrap();
    let find = |section: &str, label: &str| rows.iter().find(|r| r["section"] == section && r["label"] == label);
    assert!(find("Obj", "Entity").is_some() && find("World Transform", "Scale").is_some(), "{rows:?}");
    let mesh = rows.iter().find(|r| r["path"] == "renderer.mesh").expect("the renderer as its scene file writes it");
    assert_eq!(mesh["value"], "\"builtin:cube\"");
    // An asset's: its GUID, its .meta, what it depends on and what uses it.
    let day = done(&mut editor, &mut renderer, "inspector.debug", json!({ "asset": "Scenes/Day.scene" }))["rows"].clone();
    let day = day.as_array().unwrap();
    assert!(day.iter().any(|r| r["section"] == "Asset" && r["label"] == "GUID"), "{day:?}");
    assert!(day.iter().any(|r| r["section"] == "Used By" && r["label"].as_str().unwrap().contains("Day.level")), "{day:?}");
    // Shown in the Inspector, a row's menu copies its value.
    editor.select(None);
    assert!(editor.inspect_path("Scenes/Day.scene"));
    frames(&mut editor, &mut renderer, 3);
    let shown = editor.debug_rows_shown();
    assert!(shown.iter().any(|r| r.label == "GUID"), "{shown:?}");
    assert_eq!(done(&mut editor, &mut renderer, "inspector.mode", json!({ "mode": "normal" }))["mode"], "Normal");
}

#[test]
fn the_code_editor_is_whisk_unless_a_tool_picks_another() {
    let dir = hello_copy();
    let Some((mut renderer, mut editor)) = open(dir.path()) else { return };
    let opened = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let opens = opened.clone();
    editor.set_source_opener(Box::new(move |file, line| opens.borrow_mut().push((file.to_path_buf(), line))));
    let code_editor = |editor: &mut Editor, renderer: &mut Renderer| {
        let listed = done(editor, renderer, "settings.get", json!({}));
        listed["settings"].as_array().unwrap().iter().find(|s| s["key"] == "code_editor").unwrap().clone()
    };
    let shown = code_editor(&mut editor, &mut renderer);
    assert_eq!((shown["type"].as_str(), shown["value"].as_str()), (Some("choice"), Some("Whisk")));
    assert_eq!(shown["options"][0], "Whisk");
    let rider = done(&mut editor, &mut renderer, "settings.set", json!({ "key": "code_editor", "value": "rider" }));
    assert_eq!(rider["value"], "Rider");
    assert_eq!(code_editor(&mut editor, &mut renderer)["value"], "Rider");
    let wrong = json!({ "key": "code_editor", "value": "Notepad" });
    assert_eq!(ask(&mut editor, &mut renderer, "settings.set", wrong).unwrap_err().kind, ErrorKind::WrongValue);

    // The project opens in it too, as a command a tool can run.
    done(&mut editor, &mut renderer, "command.run", json!({ "id": "command:Open Project in Code Editor" }));
    assert_eq!(opened.borrow().as_slice(), [(editor.game.project.root.clone(), 0)]);
}

#[test]
fn a_scene_a_tool_writes_is_read_again_unless_edits_wait() {
    let dir = hello_copy();
    let Some((mut renderer, mut editor)) = open(dir.path()) else { return };
    let state = done(&mut editor, &mut renderer, "editor.state", json!({}));
    let scene = state["scenes"][0]["path"].as_str().unwrap().to_string();
    let file = dir.path().join(&scene);
    let named = |editor: &mut Editor, renderer: &mut Renderer, name: &str| {
        !done(editor, renderer, "objs.list", json!({ "name": name }))["objs"].as_array().unwrap().is_empty()
    };
    let rename = |from: &str, to: &str| {
        let text = std::fs::read_to_string(&file).unwrap();
        assert!(text.contains(from), "{scene} has no {from}");
        // The file's time must move on for the change to be seen, on file systems that keep whole seconds.
        std::thread::sleep(Duration::from_millis(1100));
        std::fs::write(&file, text.replacen(from, to, 1)).unwrap();
    };
    let first = done(&mut editor, &mut renderer, "objs.list", json!({}))["objs"][0]["name"].as_str().unwrap().to_string();
    rename(&format!("name = \"{first}\""), "name = \"Written Outside\"");
    done(&mut editor, &mut renderer, "files.look", json!({}));
    assert!(named(&mut editor, &mut renderer, "Written Outside"), "the scene was not read again");

    // With an edit waiting, the file is left until the person or the tool says.
    done(&mut editor, &mut renderer, "obj.create", json!({ "kind": "Cube", "name": "Waiting" }));
    rename("name = \"Written Outside\"", "name = \"Written Again\"");
    done(&mut editor, &mut renderer, "files.look", json!({}));
    assert!(!named(&mut editor, &mut renderer, "Written Again"), "edits not saved were lost");
    assert!(named(&mut editor, &mut renderer, "Waiting"));
    let refused = ask(&mut editor, &mut renderer, "scene.reload", json!({}));
    assert_eq!(refused.unwrap_err().kind, ErrorKind::UnsavedConflict);
    done(&mut editor, &mut renderer, "scene.reload", json!({ "discard": true }));
    assert!(named(&mut editor, &mut renderer, "Written Again"));
    assert!(!named(&mut editor, &mut renderer, "Waiting"));

    // The editor's own save is not taken for a change from outside: undo is kept.
    done(&mut editor, &mut renderer, "obj.create", json!({ "kind": "Cube", "name": "Mine" }));
    done(&mut editor, &mut renderer, "save", json!({}));
    std::thread::sleep(Duration::from_millis(600));
    done(&mut editor, &mut renderer, "files.look", json!({}));
    assert_eq!(done(&mut editor, &mut renderer, "editor.state", json!({}))["undo"], 1, "the save was read back as a change");
}

#[test]
fn a_material_variant_takes_its_parents_values_and_writes_only_its_own() {
    let dir = hello_copy();
    let Some((mut renderer, mut editor)) = open(dir.path()) else { return };
    // Numbers as close as an f32 holds them, one or several.
    let near = |value: &Value, want: &[f64]| {
        let got: Vec<f64> = match value.as_array() {
            Some(items) => items.iter().filter_map(Value::as_f64).collect(),
            None => value.as_f64().into_iter().collect(),
        };
        got.len() == want.len() && got.iter().zip(want).all(|(got, want)| (got - want).abs() < 1e-5)
    };
    let made = done(&mut editor, &mut renderer, "asset.create", json!({ "kind": "Material", "folder": "Stone" }));
    let stone = made["asset"].clone();
    let grey = json!({ "color": [0.5, 0.5, 0.5], "roughness": 0.9, "foliage": true });
    done(&mut editor, &mut renderer, "material.set", json!({ "asset": stone, "values": grey }));
    let variant = done(&mut editor, &mut renderer, "material.variant", json!({ "asset": stone }))["asset"].clone();
    let path = variant["path"].as_str().unwrap().to_string();
    assert!(path.ends_with("Variant.material"), "named after its parent: {path}");
    // At first all its parent's values, and none of its own.
    let read = done(&mut editor, &mut renderer, "material.get", json!({ "asset": variant }));
    assert!(near(&read["values"]["roughness"], &[0.9]) && read["own"] == json!([]), "{read}");
    assert_eq!(read["parent"]["path"], stone["path"]);
    // Its own roughness, and no foliage: only those written.
    let changes = json!({ "roughness": 0.3, "foliage": false });
    let read = done(&mut editor, &mut renderer, "material.set", json!({ "asset": variant, "values": changes }));
    assert_eq!((read["own"].clone(), read["cleared"].clone()), (json!(["roughness"]), json!(["foliage"])));
    let text = std::fs::read_to_string(dir.path().join(&path)).unwrap();
    assert!(text.contains("parent") && !text.contains("color"), "only what differs is written:\n{text}");
    // The parent's colour changed shows in the variant; its own roughness stays.
    let red = json!({ "color": [0.9, 0.1, 0.1] });
    done(&mut editor, &mut renderer, "material.set", json!({ "asset": stone, "values": red }));
    let read = done(&mut editor, &mut renderer, "material.get", json!({ "asset": variant }));
    let values = &read["values"];
    let followed = near(&values["color"], &[0.9, 0.1, 0.1]) && near(&values["roughness"], &[0.3]);
    // Foliage off, as a material leaves it out.
    assert!(followed && values.get("foliage").is_none_or(|on| *on == json!(false)), "{values}");
    // No material is a parent of itself, through its variants or not.
    assert!(ask(&mut editor, &mut renderer, "material.set", json!({ "asset": stone, "parent": variant })).is_err());
    assert!(ask(&mut editor, &mut renderer, "material.set", json!({ "asset": stone, "parent": stone })).is_err());
    // Without a parent it keeps how it looks, written whole.
    let read = done(&mut editor, &mut renderer, "material.set", json!({ "asset": variant, "parent": null }));
    assert!(read.get("parent").is_none() && near(&read["values"]["color"], &[0.9, 0.1, 0.1]), "{read}");
    assert!(read["own"].as_array().unwrap().iter().any(|key| key == "color"));
}

#[test]
fn a_tool_sets_a_global_shader_value_and_a_renderers_custom() {
    let dir = hello_copy();
    let madness = "[Globals]\nstruct Madness\n{\n    [Property, Range(0, 1)] float sanity = 1.0;\n    \
                   [Property, Color] float3 tint = float3(1.0, 1.0, 1.0);\n}\n";
    std::fs::create_dir_all(dir.path().join("Shaders")).unwrap();
    std::fs::write(dir.path().join("Shaders/Madness.shader"), madness).unwrap();
    let Some((mut renderer, mut editor)) = open(dir.path()) else { return };
    let listed = done(&mut editor, &mut renderer, "shader.globals", json!({}));
    let sanity = json!({ "name": "Madness.sanity", "kind": "float", "value": 1.0, "default": 1.0, "range": [0.0, 1.0] });
    assert_eq!(listed["globals"][0], sanity, "{listed}");
    assert_eq!(listed["globals"][1]["kind"], "color");
    let set = done(&mut editor, &mut renderer, "shader.global.set", json!({ "name": "Madness.sanity", "value": 3.0 }));
    assert_eq!(set["value"], 1.0, "held in its range");
    let set = done(&mut editor, &mut renderer, "shader.global.set", json!({ "name": "Madness.tint", "value": [0.5, 0.25, 0.0] }));
    assert_eq!(set["value"], json!([0.5, 0.25, 0.0]));
    let drawn = &editor.game.engine.world.resource::<voxear_render::ShaderGlobalValues>().unwrap().0;
    assert!((drawn[1][0] - 0.214).abs() < 0.001, "drawn in linear light: {drawn:?}");
    let unknown = ask(&mut editor, &mut renderer, "shader.global.set", json!({ "name": "Madness.fear", "value": 1.0 }));
    assert!(unknown.unwrap_err().message.contains("Madness.sanity, Madness.tint"), "the names it has are listed");

    // A Mesh Renderer's Custom, set as any field, and kept by the scene.
    let cube = done(&mut editor, &mut renderer, "obj.create", json!({ "kind": "Cube", "name": "Wobbly" }))["obj"].clone();
    let custom = json!({ "obj": cube, "component": "renderer", "field": "custom", "value": [0.5, 1.0, 0.0, 2.0] });
    done(&mut editor, &mut renderer, "field.set", custom);
    let read = done(&mut editor, &mut renderer, "obj.get", json!({ "obj": cube }));
    assert_eq!(field(&read, "renderer", "custom")["value"], json!([0.5, 1.0, 0.0, 2.0]));
    let saved = done(&mut editor, &mut renderer, "save", json!({}));
    let scene = std::fs::read_to_string(dir.path().join(saved["saved"][0].as_str().unwrap())).unwrap();
    assert!(scene.contains("custom = [0.5, 1.0, 0.0, 2.0]"), "{scene}");
}

#[test]
fn a_box_models_sheet_goes_out_as_a_picture_and_comes_back_painted_and_a_colour_of_it_glows() {
    let dir = hello_copy();
    let Some((mut renderer, mut editor)) = open(dir.path()) else { return };
    let made = done(&mut editor, &mut renderer, "asset.create", json!({ "kind": "Box Model", "folder": "Mobs" }));
    let model = made["asset"].clone();
    let path = model["path"].as_str().unwrap().to_string();
    let saved = done(&mut editor, &mut renderer, "box_model.sheet_save", json!({ "asset": model }))["picture"].clone();
    let picture = saved["path"].as_str().unwrap().to_string();
    assert_eq!(picture, path.replace(".boxmodel", " Sheet.png"), "beside the model, named after it");
    let sheet = voxear_render::Sheet::from_picture(&std::fs::read(dir.path().join(&picture)).unwrap()).unwrap();
    let starter = voxear_render::BoxModel::starter();
    assert_eq!(sheet, starter.sheet, "the sheet's own pixels");

    // Painted elsewhere, a pixel red, and brought back.
    let mut painted = sheet.clone();
    painted.set(3, 3, [255, 0, 0, 255]);
    std::fs::write(dir.path().join(&picture), painted.to_png().unwrap()).unwrap();
    done(&mut editor, &mut renderer, "files.look", json!({}));
    let loaded = done(&mut editor, &mut renderer, "box_model.sheet_load", json!({ "asset": model, "picture": saved }));
    assert_eq!(loaded["sheet"], json!([painted.width, painted.height]));
    let text = std::fs::read_to_string(dir.path().join(&path)).unwrap();
    assert_eq!(voxear_render::BoxModel::parse(&text).unwrap().sheet, painted, "saved with the picture's pixels");
    let refused = ask(&mut editor, &mut renderer, "box_model.sheet_load", json!({ "asset": saved, "picture": saved }));
    assert!(refused.is_err(), "a picture is no box model");

    // A colour made to glow, breathing, and kept in the file; a strength of 0 puts it out.
    let args = json!({ "asset": model, "color": [255, 0, 0], "strength": 4.0, "glow": "breathe", "speed": 0.5 });
    let glowing = done(&mut editor, &mut renderer, "box_model.glow", args);
    assert_eq!(glowing["glows"], json!([{ "color": [255, 0, 0], "strength": 4.0, "glow": "breathe", "speed": 0.5 }]));
    let text = std::fs::read_to_string(dir.path().join(&path)).unwrap();
    let glow = voxear_render::BoxModel::parse(&text).unwrap().glow_of([255, 0, 0, 255]).unwrap();
    assert_eq!((glow.strength, glow.glow), (4.0, voxear_render::Glow::Breathe));
    let args = json!({ "asset": model, "color": [255, 0, 0], "strength": 0.0 });
    assert_eq!(done(&mut editor, &mut renderer, "box_model.glow", args)["glows"], json!([]));
    let wrong = json!({ "asset": model, "color": [255, 0, 0], "strength": 1.0, "glow": "blink" });
    assert!(ask(&mut editor, &mut renderer, "box_model.glow", wrong).is_err(), "no such motion");
}

#[test]
fn a_tool_finds_ways_over_a_block_world_and_sends_a_nav_agent() {
    let dir = hello_copy();
    let Some((mut renderer, mut editor)) = open(dir.path()) else { return };
    let world = done(&mut editor, &mut renderer, "obj.create", json!({ "kind": "Empty", "name": "Blocks", "position": [0, 0, 0] }))["obj"].clone();
    done(&mut editor, &mut renderer, "component.add", json!({ "obj": world, "component": "block_world" }));
    frames(&mut editor, &mut renderer, 5);

    // The ground's top, found from high over it.
    let floor = |editor: &mut Editor, renderer: &mut Renderer, x: f32, z: f32| {
        let found = done(editor, renderer, "navigation.nearest", json!({ "at": [x, 40.0, z], "reach": 60.0 }));
        let place = found["place"].as_array().unwrap_or_else(|| panic!("no place under {x}, {z}: {found}"));
        [place[0].as_f64().unwrap(), place[1].as_f64().unwrap(), place[2].as_f64().unwrap()]
    };
    let (from, to) = (floor(&mut editor, &mut renderer, 2.5, 2.5), floor(&mut editor, &mut renderer, 20.5, 6.5));
    assert_eq!((from[0], from[2]), (2.5, 2.5), "the middle of a block, on its floor");
    let way = done(&mut editor, &mut renderer, "navigation.path", json!({ "from": from, "to": to }));
    assert_eq!(way["status"], "Complete", "{way}");
    let corners = way["corners"].as_array().unwrap();
    assert_eq!(corners.len(), 2, "straight over flat ground: {way}");
    assert!((way["length"].as_f64().unwrap() - 18.44).abs() < 0.05, "{way}");

    let status = done(&mut editor, &mut renderer, "navigation.status", json!({}));
    let kept = &status["worlds"][0];
    assert!(kept["chunks"].as_u64().unwrap() > 0 && kept["places"].as_u64().unwrap() > 0, "{status}");

    // An agent sent somewhere: listed with where it is going.
    let walker = done(&mut editor, &mut renderer, "obj.create", json!({ "kind": "Empty", "name": "Walker", "position": from }))["obj"].clone();
    done(&mut editor, &mut renderer, "component.add", json!({ "obj": walker, "component": "nav_agent" }));
    done(&mut editor, &mut renderer, "nav_agent.set_destination", json!({ "obj": walker, "to": to }));
    let agents = done(&mut editor, &mut renderer, "navigation.agents", json!({}));
    let listed = agents["agents"].as_array().unwrap().iter().find(|agent| agent["obj"] == walker).expect("the agent");
    assert_eq!(listed["destination"], json!(to), "{agents}");
    assert_eq!(done(&mut editor, &mut renderer, "navigation.status", json!({}))["agents"], 1);

    // The Navigation gizmo: a square on each place's floor round the camera, none with it off.
    done(&mut editor, &mut renderer, "view.set", json!({ "position": [10.0, from[1] + 12.0, -2.0], "look_at": [10.0, from[1], 8.0] }));
    let picture = |editor: &mut Editor, renderer: &mut Renderer, name: &str| {
        let path = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
        frames(editor, renderer, 3);
        done(editor, renderer, "capture", json!({ "view": "scene", "path": path.display().to_string() }));
        frames(editor, renderer, 3);
        image::open(&path).unwrap().to_rgba8()
    };
    let off = picture(&mut editor, &mut renderer, "navigation-gizmo-off.png");
    done(&mut editor, &mut renderer, "settings.set", json!({ "key": "nav_gizmos", "value": true }));
    let on = picture(&mut editor, &mut renderer, "navigation-gizmo-on.png");
    let tinted = off.pixels().zip(on.pixels()).filter(|(a, b)| (0..3).any(|c| a.0[c].abs_diff(b.0[c]) > 24)).count();
    assert!(tinted > (on.width() * on.height()) as usize / 4, "the ground under the camera is tinted: {tinted} pixels");
}

#[test]
fn a_tool_bakes_a_levels_nav_mesh_from_its_colliders_and_finds_a_way_over_it() {
    let dir = hello_copy();
    // A level of its own, empty, with no behaviours to play.
    let write = |path: &str, text: &str| std::fs::write(dir.path().join(path), text).unwrap();
    write("Scenes/Yard.scene", "format = 1\n");
    write("Scenes/Yard.scene.meta", "guid = \"2d2c9f3a4b5c6d7e8f9a0b1c2d3e4f5a\"\n");
    write("Levels/Yard.level", "format = 1\n\n[[scene]]\nscene = \"Scenes/Yard.scene\"\n");
    let settings = dir.path().join("voxear.toml");
    let project = std::fs::read_to_string(&settings).unwrap();
    std::fs::write(&settings, project.replace("Levels/Day.level", "Levels/Yard.level")).unwrap();
    let Some((mut renderer, mut editor)) = open(dir.path()) else { return };
    // A floor 40 metres square and a wall across it, its gap at one end.
    for (name, position, size) in [("Floor", [0.0, -0.5, 0.0], [40.0, 1.0, 40.0]), ("Wall", [0.0, 1.5, -3.0], [1.0, 3.0, 34.0])] {
        let made = done(&mut editor, &mut renderer, "obj.create", json!({ "kind": "Empty", "name": name, "position": position }));
        let obj = made["obj"].clone();
        done(&mut editor, &mut renderer, "component.add", json!({ "obj": obj, "component": "collider" }));
        done(&mut editor, &mut renderer, "field.set", json!({ "obj": obj, "component": "collider", "field": "size", "value": size }));
    }
    // A crate in the gap, a Nav Obstacle: left out of the bake, it shuts the gap once the game runs.
    let made = done(&mut editor, &mut renderer, "obj.create", json!({ "kind": "Empty", "name": "Crate", "position": [0.0, 0.75, 17.0] }));
    let crate_obj = made["obj"].clone();
    for (component, size) in [("collider", [1.5, 1.5, 6.0]), ("nav_obstacle", [1.5, 1.5, 6.0])] {
        done(&mut editor, &mut renderer, "component.add", json!({ "obj": crate_obj, "component": component }));
        done(&mut editor, &mut renderer, "field.set", json!({ "obj": crate_obj, "component": component, "field": "size", "value": size }));
    }
    done(&mut editor, &mut renderer, "save", json!({}));
    // An agent type of the project's own, an ogre, is baked for too.
    done(&mut editor, &mut renderer, "project.set", json!({ "key": "navigation.agent_1_name", "value": "Ogre" }));
    done(&mut editor, &mut renderer, "project.set", json!({ "key": "navigation.agent_1_radius", "value": 0.8 }));
    let baked = done(&mut editor, &mut renderer, "navigation.bake", json!({}));
    assert!(baked["polygons"].as_u64().unwrap() > 0, "{baked}");
    let types = baked["agent_types"].as_array().unwrap();
    let names: Vec<&str> = types.iter().map(|kind| kind["name"].as_str().unwrap()).collect();
    assert_eq!(names, ["Default", "Ogre"], "{baked}");
    let file = dir.path().join(baked["path"].as_str().unwrap());
    assert!(file.is_file(), "written beside the level: {}", file.display());
    let way = done(&mut editor, &mut renderer, "navigation.path", json!({ "from": [-8.0, 0.0, 5.0], "to": [8.0, 0.0, 5.0] }));
    assert_eq!(way["status"], "Complete", "{way}");
    let corners = way["corners"].as_array().unwrap();
    assert!(corners.len() > 2, "round the wall's end: {way}");
    assert!(corners.iter().any(|corner| corner[2].as_f64().unwrap() > 13.0), "through the gap: {way}");

    // The gizmo shows the mesh: its polygons over the floor, none on the wall's top.
    done(&mut editor, &mut renderer, "view.set", json!({ "position": [-6.0, 14.0, -14.0], "look_at": [0.0, 0.0, 0.0] }));
    let picture = |editor: &mut Editor, renderer: &mut Renderer, name: &str| {
        let path = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
        frames(editor, renderer, 3);
        done(editor, renderer, "capture", json!({ "view": "scene", "path": path.display().to_string() }));
        frames(editor, renderer, 3);
        image::open(&path).unwrap().to_rgba8()
    };
    let off = picture(&mut editor, &mut renderer, "nav-mesh-gizmo-off.png");
    done(&mut editor, &mut renderer, "settings.set", json!({ "key": "nav_gizmos", "value": true }));
    let on = picture(&mut editor, &mut renderer, "nav-mesh-gizmo-on.png");
    let tinted = off.pixels().zip(on.pixels()).filter(|(a, b)| (0..3).any(|c| a.0[c].abs_diff(b.0[c]) > 24)).count();
    assert!(tinted > (on.width() * on.height()) as usize / 10, "the floor is tinted: {tinted} pixels");

    // Playing, the crate carves: the way through the gap is shut.
    done(&mut editor, &mut renderer, "play", json!({}));
    let began = Instant::now();
    let shut = loop {
        frames(&mut editor, &mut renderer, 2);
        let way = done(&mut editor, &mut renderer, "navigation.path", json!({ "from": [-8.0, 0.0, 5.0], "to": [8.0, 0.0, 5.0] }));
        if way["status"] != "Complete" || began.elapsed() > Duration::from_secs(10) {
            break way;
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    assert_eq!(shut["status"], "Partial", "{shut}");
    let status = done(&mut editor, &mut renderer, "navigation.status", json!({}));
    assert_eq!((status["obstacles"].clone(), status["carving"].clone()), (json!(1), json!(1)), "{status}");
    editor.stop(&mut renderer);
}

#[test]
fn every_component_and_its_fields_are_reached() {
    let dir = hello_copy();
    let Some((mut renderer, mut editor)) = open(dir.path()) else { return };
    // Hello predates modules, so it has every one, and every component is offered.
    let components = done(&mut editor, &mut renderer, "components", json!({}));
    let built_in: Vec<String> = components["components"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|c| c["script"] == false && c["offered"] == true)
        .map(|c| c["component"].as_str().unwrap().to_string())
        .collect();
    assert!(built_in.len() >= 40, "only {} components are offered", built_in.len());
    let mut problems = Vec::new();
    for component in &built_in {
        let made = done(&mut editor, &mut renderer, "obj.create", json!({ "kind": "Empty", "name": component }));
        let obj = made["obj"].clone();
        if let Err(error) = ask(&mut editor, &mut renderer, "component.add", json!({ "obj": obj, "component": component })) {
            problems.push(format!("{component}: could not be added: {error}"));
            continue;
        }
        let shown = done(&mut editor, &mut renderer, "obj.get", json!({ "obj": obj }));
        let on_obj = shown["components"].as_array().unwrap().iter().find(|c| {
            c["component"] == component.as_str() || (component == "voxel_terrain" && c["component"] == "block_world")
        });
        let Some(on_obj) = on_obj else {
            problems.push(format!("{component}: added, but obj.get does not show it"));
            continue;
        };
        let id = on_obj["component"].as_str().unwrap().to_string();
        let fields = on_obj["fields"].as_array().unwrap();
        let mut names: Vec<&str> = fields.iter().map(|f| f["field"].as_str().unwrap()).collect();
        names.sort_unstable();
        if names.windows(2).any(|pair| pair[0] == pair[1]) {
            problems.push(format!("{component}: two fields share a name: {names:?}"));
        }
        // Each value set back as it is: the field is found, its value read, and taken as written.
        for field in fields {
            let kind = field["type"].as_str().unwrap();
            let kinds = ["number", "whole", "toggle", "text", "vector", "color", "choice", "curve", "gradient", "axes"];
            if !kinds.contains(&kind) {
                continue;
            }
            let set = json!({ "obj": obj, "component": id, "field": field["field"], "value": field["value"] });
            if let Err(error) = ask(&mut editor, &mut renderer, "field.set", set) {
                problems.push(format!("{component}.{}: {error}", field["field"]));
            }
        }
        if let Err(error) = ask(&mut editor, &mut renderer, "component.remove", json!({ "obj": obj, "component": id })) {
            problems.push(format!("{component}: could not be removed: {error}"));
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

#[test]
fn a_tool_holds_a_body_and_a_character_to_a_plane() {
    let dir = hello_copy();
    let Some((mut renderer, mut editor)) = open(dir.path()) else { return };
    let made = done(&mut editor, &mut renderer, "obj.create", json!({ "kind": "Empty", "name": "Crate" }));
    let obj = made["obj"].clone();
    for component in ["collider", "rigidbody", "character"] {
        done(&mut editor, &mut renderer, "component.add", json!({ "obj": obj, "component": component }));
    }
    let set = |component: &str, field: &str, value: Value| json!({ "obj": obj, "component": component, "field": field, "value": value });
    done(&mut editor, &mut renderer, "field.set", set("rigidbody", "freeze_position", json!({ "z": true })));
    done(&mut editor, &mut renderer, "field.set", set("rigidbody", "freeze_rotation", json!([true, true, false])));
    done(&mut editor, &mut renderer, "field.set", set("character", "freeze_position", json!({ "Z": true })));
    let wrong = ask(&mut editor, &mut renderer, "field.set", set("rigidbody", "freeze_position", json!({ "w": true })));
    assert_eq!(wrong.unwrap_err().kind, ErrorKind::WrongValue);
    let shown = done(&mut editor, &mut renderer, "obj.get", json!({ "obj": obj }));
    let held = field(&shown, "rigidbody", "freeze_position");
    assert_eq!(
        (&held["type"], &held["value"]),
        (&json!("axes"), &json!({ "x": false, "y": false, "z": true })),
        "{shown}"
    );
    assert_eq!(field(&shown, "rigidbody", "freeze_rotation")["value"], json!({ "x": true, "y": true, "z": false }));
    assert_eq!(field(&shown, "character", "freeze_position")["value"], json!({ "x": false, "y": false, "z": true }));
    assert_eq!(field(&shown, "rigidbody", "freeze_position")["label"], "Freeze position");
}

/// A behaviour whose fields point at an Obj and at an Obj's camera, as a
/// script's description has them.
const FOLLOWER: &str = r#"{"behaviours": [{"name": "Hello.Follower", "bases": [], "interfaces": [], "fields": [
  {"name": "Target", "type": {"kind": "obj"}, "default": null},
  {"name": "Eye", "type": {"kind": "component", "name": "Voxear.Camera"}, "default": null}
]}], "components": [], "types": {}, "commands": []}"#;

#[test]
fn a_scripts_obj_and_camera_fields_take_their_targets_and_read_them_back() {
    let dir = hello_copy();
    let Some((mut renderer, mut editor)) = open(dir.path()) else { return };
    editor.set_script_types(voxear_engine::script_types::parse(FOLLOWER).unwrap());
    let follower = done(&mut editor, &mut renderer, "obj.create", json!({ "kind": "Empty", "name": "Follower" }))["obj"].clone();
    let camera = done(&mut editor, &mut renderer, "obj.create", json!({ "kind": "Camera", "name": "Eye" }))["obj"].clone();
    let ball = done(&mut editor, &mut renderer, "objs.list", json!({ "name": "Chrome Ball" }))["objs"][0]["obj"].clone();
    done(&mut editor, &mut renderer, "component.add", json!({ "obj": follower, "component": "Hello.Follower" }));

    // The camera field offers the Objs with a camera.
    let eye = json!({ "obj": follower, "component": "Hello.Follower", "field": "Eye" });
    let choices = done(&mut editor, &mut renderer, "field.choices", eye.clone());
    let offered: Vec<&Value> = choices["choices"].as_array().unwrap().iter().map(|c| &c["value"]).collect();
    assert!(offered.contains(&&camera), "the camera field offers no camera: {choices}");

    for (field, target) in [("Eye", &camera), ("Target", &ball)] {
        let set = json!({ "obj": follower, "component": "Hello.Follower", "field": field, "value": target });
        done(&mut editor, &mut renderer, "field.set", set);
    }
    let shown = done(&mut editor, &mut renderer, "obj.get", json!({ "obj": follower }));
    assert_eq!(field(&shown, "Hello.Follower", "Eye")["value"], camera, "{shown}");
    assert_eq!(field(&shown, "Hello.Follower", "Target")["value"], ball, "{shown}");
}

#[test]
fn a_tool_gives_a_camera_rig_its_targets_and_shakes_it_while_playing() {
    let dir = hello_copy();
    // A level of its own, empty, with no behaviours to play.
    let write = |path: &str, text: &str| std::fs::write(dir.path().join(path), text).unwrap();
    write("Scenes/Yard.scene", "format = 1\n");
    write("Scenes/Yard.scene.meta", "guid = \"6a1f0c2e3b4d5e6f708192a3b4c5d6e7\"\n");
    write("Levels/Yard.level", "format = 1\n\n[[scene]]\nscene = \"Scenes/Yard.scene\"\n");
    let settings = dir.path().join("voxear.toml");
    let project = std::fs::read_to_string(&settings).unwrap();
    std::fs::write(&settings, project.replace("Levels/Day.level", "Levels/Yard.level")).unwrap();
    let Some((mut renderer, mut editor)) = open(dir.path()) else { return };
    let made = |editor: &mut Editor, renderer: &mut Renderer, kind: &str, name: &str, position: [f32; 3]| {
        let made = done(editor, renderer, "obj.create", json!({ "kind": kind, "name": name, "position": position }));
        made["obj"].clone()
    };
    let eye = made(&mut editor, &mut renderer, "Camera", "Rig Eye", [0.0, 0.0, -30.0]);
    let one = made(&mut editor, &mut renderer, "Empty", "Player One", [-4.0, 50.0, 0.0]);
    let two = made(&mut editor, &mut renderer, "Empty", "Player Two", [4.0, 52.0, 0.0]);
    done(&mut editor, &mut renderer, "component.add", json!({ "obj": eye, "component": "camera_rig" }));
    // The row after the targets adds one: `targets` with none yet, then `targets#2`.
    for (field, target) in [("targets", &one), ("targets#2", &two)] {
        let set = json!({ "obj": eye, "component": "camera_rig", "field": field, "value": target });
        assert_eq!(done(&mut editor, &mut renderer, "field.set", set)["changed"], true);
    }
    let settings = [("side_view", json!(true)), ("follow_damping", json!(0.0)), ("dead_zone", json!([0.0, 0.0]))];
    for (name, value) in settings {
        let set = json!({ "obj": eye, "component": "camera_rig", "field": name, "value": value });
        done(&mut editor, &mut renderer, "field.set", set);
    }
    let shown = done(&mut editor, &mut renderer, "obj.get", json!({ "obj": eye }));
    assert_eq!(field(&shown, "camera_rig", "targets")["value"], one, "{shown}");
    assert_eq!(field(&shown, "camera_rig", "targets#2")["value"], two, "{shown}");
    assert_eq!(field(&shown, "camera_rig", "side_view")["value"], true, "{shown}");
    // Not shaken while editing: the rig moves only in play.
    let shake = |obj: &Value, amount: f32| json!({ "obj": obj, "amount": amount, "duration": 1.0 });
    let refused = ask(&mut editor, &mut renderer, "camera_rig.shake", shake(&one, 0.5));
    assert!(refused.is_err(), "Player One has no Camera Rig");
    frames(&mut editor, &mut renderer, 2);
    let still = done(&mut editor, &mut renderer, "obj.get", json!({ "obj": eye }));
    assert_eq!(still["position"], json!([0.0, 0.0, -30.0]), "{still}");

    done(&mut editor, &mut renderer, "play", json!({}));
    frames(&mut editor, &mut renderer, 3);
    let framed = done(&mut editor, &mut renderer, "obj.get", json!({ "obj": eye }));
    let at: Vec<f64> = framed["position"].as_array().unwrap().iter().map(|n| n.as_f64().unwrap()).collect();
    assert!(at[0].abs() < 0.01 && (at[1] - 51.0).abs() < 0.01, "between the players: {framed}");
    let shaken = done(&mut editor, &mut renderer, "camera_rig.shake", shake(&eye, 0.5));
    assert!(shaken["shaking"].as_f64().unwrap() > 0.4, "{shaken}");
    let every = done(&mut editor, &mut renderer, "camera_rig.shake", json!({ "amount": 0.2, "duration": 0.5 }));
    assert_eq!(every["shaken"], 1, "{every}");
    done(&mut editor, &mut renderer, "stop", json!({}));
}

#[test]
fn a_maps_open_action_is_set_from_its_menu() {
    let dir = hello_copy();
    let Some((mut renderer, mut editor)) = open(dir.path()) else { return };
    let map = done(&mut editor, &mut renderer, "obj.create", json!({ "kind": "Empty", "name": "Map" }))["obj"].clone();
    done(&mut editor, &mut renderer, "component.add", json!({ "obj": map, "component": "map" }));
    let action = json!({ "obj": map, "component": "map", "field": "open_action" });
    let choices = done(&mut editor, &mut renderer, "field.choices", action.clone());
    let picked = choices["choices"].as_array().unwrap().iter().find(|c| !c["value"].is_null()).cloned();
    let Some(picked) = picked else { return eprintln!("skipping: Hello has no input actions to open a map with") };
    let mut set = action.clone();
    set["value"] = picked["value"].clone();
    done(&mut editor, &mut renderer, "field.set", set);
    let shown = done(&mut editor, &mut renderer, "obj.get", json!({ "obj": map }));
    assert_eq!(field(&shown, "map", "open_action")["value"], picked["value"], "{shown}");
    // By its label, as the menu shows it, too.
    let mut by_label = action;
    by_label["value"] = json!(null);
    done(&mut editor, &mut renderer, "field.set", by_label.clone());
    by_label["value"] = picked["label"].clone();
    assert_eq!(done(&mut editor, &mut renderer, "field.set", by_label)["changed"], true);
}

#[test]
fn a_tool_carves_and_fills_an_endless_voxel_volume_each_one_step_to_undo() {
    let dir = hello_copy();
    let Some((mut renderer, mut editor)) = open(dir.path()) else { return };
    let made = done(
        &mut editor,
        &mut renderer,
        "obj.create",
        json!({ "kind": "Empty", "name": "Voxels", "position": [0, 0, 0] }),
    );
    let volume = made["obj"].clone();
    done(&mut editor, &mut renderer, "component.add", json!({ "obj": volume, "component": "voxel_volume" }));
    let endless = json!({ "obj": volume, "component": "voxel_volume", "field": "endless", "value": true });
    done(&mut editor, &mut renderer, "field.set", endless);
    let carved = done(&mut editor, &mut renderer, "voxels.carve", json!({ "at": [4.0, 3.0, 4.0], "radius": 1.5 }));
    assert_eq!(carved["reached"], 1);
    let filled = json!({ "at": [6.0, 3.0, 4.0], "radius": 1.0, "material": "rock", "obj": volume });
    assert_eq!(done(&mut editor, &mut renderer, "voxels.fill", filled)["reached"], 1);
    let wrong = json!({ "at": [6.0, 3.0, 4.0], "radius": 1.0, "material": "lava" });
    let refused = ask(&mut editor, &mut renderer, "voxels.fill", wrong).unwrap_err();
    assert_eq!(refused.kind, ErrorKind::WrongValue, "{refused}");
    let entity = link::resolve_obj(&editor.game, &volume).unwrap();
    let edits =
        |editor: &Editor| editor.game.engine.world.get::<voxear_render::VoxelVolume>(entity).unwrap().edits.clone();
    let both = edits(&editor);
    assert_eq!(both.len(), 2);
    assert_eq!(both[1].fill, Some(voxear_render::VoxelMaterial::Rock));
    done(&mut editor, &mut renderer, "undo", json!({}));
    assert_eq!(edits(&editor).len(), 1, "the fill taken back alone");
    frames(&mut editor, &mut renderer, 5);
    let saved = done(&mut editor, &mut renderer, "save", json!({}));
    let scene = std::fs::read_to_string(dir.path().join(saved["saved"][0].as_str().unwrap())).unwrap();
    assert!(scene.contains("radius = 1.5") && !scene.contains("fill = \"rock\""), "the carve saved alone:\n{scene}");
    // A cobbled box and a tinted area of flagstones, then voxels dug and placed, each one step to undo.
    let boxed = json!({ "at": [4.0, 3.0, 4.0], "size": [2.0, 0.5, 2.0], "turn": 20, "material": "cobbles", "clear": 1.0 });
    assert_eq!(done(&mut editor, &mut renderer, "voxels.box", boxed)["reached"], 1);
    let area = json!({ "points": [[0, 0], [3, 0], [3, 3]], "low": 2.0, "high": 2.5, "material": "flagstones", "tint": [200, 60, 60] });
    assert_eq!(done(&mut editor, &mut renderer, "voxels.area", area)["reached"], 1);
    let paving = json!({ "points": [[0, 0], [3, 0], [3, 3]], "low": 2.0, "high": 2.5, "material": "lava" });
    assert_eq!(ask(&mut editor, &mut renderer, "voxels.area", paving).unwrap_err().kind, ErrorKind::WrongValue);
    let dug = done(&mut editor, &mut renderer, "voxels.dig", json!({ "points": [[4.03, 2.97, 4.03], [4.1, 2.97, 4.03]] }));
    assert_eq!(dug["set"], 2);
    let placed = json!({ "points": [[5.03, 3.03, 5.03]], "material": "bricks", "tint": [200, 40, 40] });
    assert_eq!(done(&mut editor, &mut renderer, "voxels.place", placed)["set"], 1);
    let set = |editor: &Editor| editor.game.engine.world.get::<voxear_render::VoxelVolume>(entity).unwrap().changes.count();
    assert_eq!(set(&editor), 3);
    done(&mut editor, &mut renderer, "undo", json!({}));
    assert_eq!(set(&editor), 2, "the placing taken back alone");
    frames(&mut editor, &mut renderer, 5);
    let saved = done(&mut editor, &mut renderer, "save", json!({}));
    let path = saved["saved"].as_array().unwrap().iter().filter_map(|p| p.as_str()).find(|p| !p.ends_with(".vxr")).unwrap().to_string();
    let scene = std::fs::read_to_string(dir.path().join(&path)).unwrap();
    for written in ["shape = \"box\"", "shape = \"area\"", "fill = \"cobbles\"", "tint = [200, 60, 60]", "regions = [[0, 0]]"] {
        assert!(scene.contains(written), "{written} saved:\n{scene}");
    }
    let regions: Vec<_> = std::fs::read_dir(dir.path().join(format!("{path}.voxels")))
        .unwrap()
        .flatten()
        .flat_map(|volume| std::fs::read_dir(volume.path()).unwrap().flatten().map(|file| file.path()))
        .collect();
    assert_eq!(regions.len(), 1, "one region file: {regions:?}");
    // A frame built anchored, aimed at this volume; its changes captured, reset and put back, each one step to undo.
    // Saved, the scene was read again: the volume is another entity now. Out of play it has no scene of its own to
    // go back to: reset, it is empty, and the edits are put back into an empty volume.
    let entity = link::resolve_obj(&editor.game, &volume).unwrap();
    let volume_of = |editor: &Editor| editor.game.engine.world.get::<voxear_render::VoxelVolume>(entity).unwrap().clone();
    let edits = |editor: &Editor| volume_of(editor).edits.clone();
    let set = |editor: &Editor| volume_of(editor).changes.count();
    let frame = json!({ "at": [4.0, 8.0, 4.0], "size": [3.0, 0.5, 1.0], "material": "ashlar", "anchored": true, "obj": volume });
    assert_eq!(done(&mut editor, &mut renderer, "voxels.box", frame)["reached"], 1);
    assert!(edits(&editor).last().unwrap().anchored);
    let captured = done(&mut editor, &mut renderer, "voxels.capture", json!({ "obj": volume }));
    let text = captured["volumes"][0]["edits"].clone();
    assert!(captured["volumes"][0]["bytes"].as_u64().unwrap() < 400, "{captured}");
    let built = (edits(&editor), set(&editor));
    assert_eq!(done(&mut editor, &mut renderer, "voxels.reset", json!({ "obj": volume }))["reached"], 1);
    assert_eq!((edits(&editor).len(), set(&editor)), (0, 0), "emptied");
    assert_eq!(done(&mut editor, &mut renderer, "voxels.apply", json!({ "obj": volume, "edits": text }))["applied"], true);
    assert_eq!((edits(&editor), set(&editor)), built, "put back");
    done(&mut editor, &mut renderer, "undo", json!({}));
    assert_eq!((edits(&editor).len(), set(&editor)), (0, 0), "the putting back taken back");
    done(&mut editor, &mut renderer, "undo", json!({}));
    assert_eq!((edits(&editor), set(&editor)), built, "the reset taken back");
    let refused = ask(&mut editor, &mut renderer, "voxels.apply", json!({ "obj": volume, "edits": "not edits" })).unwrap_err();
    assert_eq!(refused.kind, ErrorKind::BadArguments, "{refused}");
    assert_eq!((edits(&editor), set(&editor)), built, "left as it was");
    // A crate of a set size, no ground of its own, far off: a box built in it, aimed and not, and a ray meets it.
    let crate_ = done(&mut editor, &mut renderer, "obj.create", json!({ "kind": "Empty", "name": "Crate", "position": [40, 0, 0] }));
    let crate_ = crate_["obj"].clone();
    done(&mut editor, &mut renderer, "component.add", json!({ "obj": crate_, "component": "voxel_volume" }));
    let bare = json!({ "obj": crate_, "component": "voxel_volume", "field": "ground", "value": false });
    done(&mut editor, &mut renderer, "field.set", bare);
    let floor = json!({ "at": [44.0, 0.0, 4.0], "size": [8.0, 1.0, 8.0], "material": "rock", "obj": crate_ });
    assert_eq!(done(&mut editor, &mut renderer, "voxels.box", floor)["reached"], 1);
    // Not aimed, a wall reaches the endless volume too, endless across the ground.
    let wall = json!({ "at": [42.0, 1.0, 4.0], "size": [0.5, 2.0, 8.0], "material": "bricks" });
    assert_eq!(done(&mut editor, &mut renderer, "voxels.box", wall)["reached"], 2);
    let down = json!({ "from": [45.0, 6.0, 4.0], "direction": [0, -1, 0], "obj": crate_ });
    let met = done(&mut editor, &mut renderer, "voxels.raycast", down);
    assert_eq!(met["obj"], crate_, "{met}");
    assert!((met["point"][1].as_f64().unwrap() - 1.0).abs() < 1e-3, "on the floor: {met}");
    let crate_volume = link::resolve_obj(&editor.game, &crate_).unwrap();
    let crate_edits = editor.game.engine.world.get::<voxear_render::VoxelVolume>(crate_volume).unwrap().edits.len();
    assert_eq!(crate_edits, 2, "its floor and the wall");
    // Opened again, the voxels dug come back from their region.
    drop(editor);
    let Some((_, editor)) = open(dir.path()) else { return };
    let volume = editor.game.engine.world.query_ref::<&voxear_render::VoxelVolume>().into_iter().find(|v| v.endless).cloned();
    assert_eq!(volume.map(|v| v.changes.count()), Some(2), "the voxels dug, read back");
}

#[test]
fn a_tool_pours_water_into_a_pit_it_dug_which_fills_no_ground_one_step_to_undo_and_is_saved() {
    let dir = hello_copy();
    let Some((mut renderer, mut editor)) = open(dir.path()) else { return };
    let made = done(&mut editor, &mut renderer, "obj.create", json!({ "kind": "Empty", "name": "Pond", "position": [0, 0, 0] }));
    let volume = made["obj"].clone();
    done(&mut editor, &mut renderer, "component.add", json!({ "obj": volume, "component": "voxel_volume" }));
    let endless = json!({ "obj": volume, "component": "voxel_volume", "field": "endless", "value": true });
    done(&mut editor, &mut renderer, "field.set", endless);
    // Flat ground: among hills the water would fill the hollow between them too.
    let flat = json!({ "obj": volume, "component": "voxel_volume", "field": "hills", "value": 0.0 });
    done(&mut editor, &mut renderer, "field.set", flat);
    let ground = done(&mut editor, &mut renderer, "voxels.raycast", json!({ "from": [4.0, 40.0, 4.0], "direction": [0, -1, 0] }));
    let top = ground["point"][1].as_f64().unwrap() as f32;
    // On open ground water runs away.
    let away = json!({ "points": [[4.03, top + 0.03, 4.03]], "material": "water" });
    assert_eq!(done(&mut editor, &mut renderer, "voxels.place", away)["set"], 0);
    // A pit 2 m across and half a metre deep, then water poured into it: it fills the pit to its rim.
    let pit = json!({ "at": [4.0, top - 0.5, 4.0], "size": [2.0, 0.5, 2.0] });
    assert_eq!(done(&mut editor, &mut renderer, "voxels.box", pit)["reached"], 1);
    let poured = json!({ "points": [[4.03, top + 0.5, 4.03]], "material": "water" });
    assert_eq!(done(&mut editor, &mut renderer, "voxels.place", poured)["set"], 32 * 32 * 8);
    let entity = link::resolve_obj(&editor.game, &volume).unwrap();
    let water = |editor: &Editor| {
        let volume = editor.game.engine.world.get::<voxear_render::VoxelVolume>(entity).unwrap();
        volume.changes.water_in(voxear_core::math::IVec3::splat(-100_000), voxear_core::math::IVec3::splat(100_000)).len()
    };
    assert_eq!(water(&editor), 32 * 32 * 8);
    let at = done(&mut editor, &mut renderer, "voxels.water_at", json!({ "at": [4.0, top - 0.2, 4.0] }));
    assert!((at["height"].as_f64().unwrap() as f32 - top).abs() < 0.01, "{at}");
    // Its rays pass through it to the bed.
    let bed = done(&mut editor, &mut renderer, "voxels.raycast", json!({ "from": [4.0, 40.0, 4.0], "direction": [0, -1, 0] }));
    assert!((bed["point"][1].as_f64().unwrap() as f32 - (top - 0.5)).abs() < 0.05, "{bed}");
    // Undone, the pit is dry again.
    done(&mut editor, &mut renderer, "undo", json!({}));
    assert_eq!(water(&editor), 0);
    // A ball of water half as deep as the pit fills it no higher.
    let ball = json!({ "at": [4.0, top - 0.375, 4.0], "radius": 0.125, "material": "water" });
    assert_eq!(done(&mut editor, &mut renderer, "voxels.fill", ball)["reached"], 1);
    assert_eq!(water(&editor), 32 * 32 * 4);
    frames(&mut editor, &mut renderer, 5);
    let saved = done(&mut editor, &mut renderer, "save", json!({}));
    let path = saved["saved"].as_array().unwrap().iter().filter_map(|p| p.as_str()).find(|p| !p.ends_with(".vxr")).unwrap().to_string();
    let scene = std::fs::read_to_string(dir.path().join(&path)).unwrap();
    assert!(!scene.contains("fill = \"water\""), "water is never an edit:\n{scene}");
    drop(editor);
    let Some((_, editor)) = open(dir.path()) else { return };
    let volume = editor.game.engine.world.query_ref::<&voxear_render::VoxelVolume>().into_iter().find(|v| v.endless).cloned();
    let read = volume.map(|v| v.changes.water_in(voxear_core::math::IVec3::splat(-100_000), voxear_core::math::IVec3::splat(100_000)).len());
    assert_eq!(read, Some(32 * 32 * 4), "the water, read back from its region");
}

#[test]
fn a_tool_cuts_an_endless_volumes_grass_which_fades_one_step_to_undo_and_is_saved() {
    let dir = hello_copy();
    let Some((mut renderer, mut editor)) = open(dir.path()) else { return };
    let made = done(&mut editor, &mut renderer, "obj.create", json!({ "kind": "Empty", "name": "Voxels", "position": [0, 0, 0] }));
    let volume = made["obj"].clone();
    done(&mut editor, &mut renderer, "component.add", json!({ "obj": volume, "component": "voxel_volume" }));
    let endless = json!({ "obj": volume, "component": "voxel_volume", "field": "endless", "value": true });
    done(&mut editor, &mut renderer, "field.set", endless);
    // A ray meeting cover stops in the grass, over where it meets the ground.
    let down = |cover: bool| json!({ "from": [4.03, 10.0, 4.03], "direction": [0, -1, 0], "cover": cover });
    let ground = done(&mut editor, &mut renderer, "voxels.raycast", down(false));
    let grass = done(&mut editor, &mut renderer, "voxels.raycast", down(true));
    assert!(grass["cover"] == true && grass["distance"].as_f64() < ground["distance"].as_f64(), "{grass} over {ground}");
    let cut = done(&mut editor, &mut renderer, "voxels.cut", json!({ "at": grass["point"], "radius": 1.0 }));
    assert_eq!(cut["reached"], 1, "{cut}");
    assert!(cut["columns"].as_u64().unwrap() > 500, "{cut}");
    // It fades over the next frames, and is met by the ray no more.
    frames(&mut editor, &mut renderer, 60);
    let after = done(&mut editor, &mut renderer, "voxels.raycast", down(true));
    assert_eq!(after["cover"], false, "{after}");
    let refused = ask(&mut editor, &mut renderer, "voxels.cut", json!({ "at": [0, 0, 0] })).unwrap_err();
    assert_eq!(refused.kind, ErrorKind::BadArguments, "no radius: {refused}");
    // Felled trees stamped back, and the grass growing back in two minutes, as the Inspector sets them.
    for (field, value) in [("felled", json!("Stamped")), ("regrow", json!(120.0))] {
        let set = json!({ "obj": volume, "component": "voxel_volume", "field": field, "value": value });
        assert_eq!(done(&mut editor, &mut renderer, "field.set", set)["changed"], true);
    }
    let saved = done(&mut editor, &mut renderer, "save", json!({}));
    let path = saved["saved"].as_array().unwrap().iter().filter_map(|p| p.as_str()).find(|p| !p.ends_with(".vxr")).unwrap().to_string();
    let scene = std::fs::read_to_string(dir.path().join(&path)).unwrap();
    for written in ["felled = \"stamped\"", "regrow = 120.0", "regions = [[0, 0]]"] {
        assert!(scene.contains(written), "{written} saved:\n{scene}");
    }
    let entity = link::resolve_obj(&editor.game, &volume).unwrap();
    let cut_columns = |editor: &Editor| editor.game.engine.world.get::<voxear_render::VoxelVolume>(entity).unwrap().changes.cuts().count();
    assert!(cut_columns(&editor) > 0);
    // The settings and then the cut taken back, a step each.
    for _ in 0..3 {
        done(&mut editor, &mut renderer, "undo", json!({}));
    }
    assert_eq!(cut_columns(&editor), 0, "the cut taken back");
}

#[test]
fn a_tool_blasts_a_bridges_pier_and_its_span_is_taken_away_one_step_to_undo() {
    let dir = hello_copy();
    let Some((mut renderer, mut editor)) = open(dir.path()) else { return };
    let made = done(&mut editor, &mut renderer, "obj.create", json!({ "kind": "Empty", "name": "Voxels", "position": [0, 0, 0] }));
    let volume = made["obj"].clone();
    done(&mut editor, &mut renderer, "component.add", json!({ "obj": volume, "component": "voxel_volume" }));
    let endless = json!({ "obj": volume, "component": "voxel_volume", "field": "endless", "value": true });
    done(&mut editor, &mut renderer, "field.set", endless);
    // A span on one pier of stone, over the ground.
    let ground = done(&mut editor, &mut renderer, "voxels.raycast", json!({ "from": [4.0, 20.0, 4.0], "direction": [0, -1, 0] }));
    let y = ground["point"][1].as_f64().unwrap();
    let pier = json!({ "at": [4.0, y - 0.2, 4.0], "size": [0.5, 2.2, 0.5], "material": "ashlar" });
    done(&mut editor, &mut renderer, "voxels.box", pier);
    let span = json!({ "at": [5.0, y + 2.0, 4.0], "size": [3.0, 0.25, 1.0], "material": "cobbles" });
    done(&mut editor, &mut renderer, "voxels.box", span);
    // Its pier blown through: in the editor the span is taken away at once, nothing falling.
    let blast = done(&mut editor, &mut renderer, "voxels.blast", json!({ "at": [4.0, y + 1.0, 4.0], "radius": 0.6 }));
    assert_eq!(blast["reached"], 1, "{blast}");
    assert!(blast["dug"].as_u64().unwrap() > 500, "{blast}");
    let pieces = blast["pieces"].as_array().unwrap();
    assert!(!pieces.is_empty() && pieces.iter().all(|piece| piece["obj"].is_null()), "{blast}");
    assert!(pieces.iter().any(|piece| piece["voxels"].as_u64().unwrap() > 3000), "the span: {blast}");
    let settled = done(&mut editor, &mut renderer, "voxels.settled", json!({}));
    assert_eq!((settled["settled"].clone(), settled["falling"].clone()), (json!(true), json!(0)), "{settled}");
    let over = json!({ "from": [5.5, y + 5.0, 4.0], "direction": [0, -1, 0] });
    let hit = done(&mut editor, &mut renderer, "voxels.raycast", over.clone());
    assert!(hit["point"][1].as_f64().unwrap() < y + 0.5, "the span is gone: {hit}");
    // One step to undo: the span is back.
    done(&mut editor, &mut renderer, "undo", json!({}));
    let hit = done(&mut editor, &mut renderer, "voxels.raycast", over);
    assert!(hit["point"][1].as_f64().unwrap() > y + 2.0, "the span back: {hit}");
    // What holds and how loads are found, as the Inspector sets them, and saved.
    for (field, value) in [("anchor", json!("Ground")), ("strain", json!("Paths")), ("built", json!("Wood")), ("most_pieces", json!(8.0))] {
        let set = json!({ "obj": volume, "component": "voxel_volume", "field": field, "value": value });
        assert_eq!(done(&mut editor, &mut renderer, "field.set", set)["changed"], true, "{field}");
    }
    let saved = done(&mut editor, &mut renderer, "save", json!({}));
    let path = saved["saved"].as_array().unwrap().iter().filter_map(|p| p.as_str()).find(|p| !p.ends_with(".vxr")).unwrap().to_string();
    let scene = std::fs::read_to_string(dir.path().join(&path)).unwrap();
    for written in ["anchor = \"ground\"", "strain = \"paths\"", "built = \"wood\"", "most_pieces = 8"] {
        assert!(scene.contains(written), "{written} saved:\n{scene}");
    }
}

#[test]
fn a_tool_reads_what_the_voxel_volumes_cost_over_the_network_and_there_is_nothing_outside_a_session() {
    let dir = hello_copy();
    let Some((mut renderer, mut editor)) = open(dir.path()) else { return };
    let net = done(&mut editor, &mut renderer, "net.voxels", json!({}));
    assert!(net["role"].is_null(), "no session: {net}");
    assert_eq!(net["players"], json!([]), "{net}");
    assert_eq!(net["refusals"], json!([]), "{net}");
    assert_eq!(net["predicted"], 0, "{net}");
    let allowed = net["rules"]["allowed"].as_array().unwrap();
    assert_eq!(allowed.len(), 10, "every kind allowed unless set: {net}");
    assert_eq!(net["rules"]["largest"], 24.0, "{net}");
}

#[test]
fn a_tool_ties_a_rope_to_what_was_built_which_the_inspector_sets_and_the_scene_saves() {
    let dir = hello_copy();
    let Some((mut renderer, mut editor)) = open(dir.path()) else { return };
    let made = done(&mut editor, &mut renderer, "obj.create", json!({ "kind": "Empty", "name": "Voxels", "position": [0, 0, 0] }));
    let volume = made["obj"].clone();
    done(&mut editor, &mut renderer, "component.add", json!({ "obj": volume, "component": "voxel_volume" }));
    let endless = json!({ "obj": volume, "component": "voxel_volume", "field": "endless", "value": true });
    done(&mut editor, &mut renderer, "field.set", endless);
    // A cage built in the air, a rope tied over it.
    let cage = json!({ "at": [4.0, 6.0, 4.0], "size": [1.0, 1.0, 1.0], "material": "planks" });
    done(&mut editor, &mut renderer, "voxels.box", cage);
    let tied = done(&mut editor, &mut renderer, "voxels.rope", json!({ "tied": [4.0, 9.0, 4.0], "holds": [4.0, 6.9, 4.0] }));
    let rope = tied["obj"].clone();
    assert!((tied["length"].as_f64().unwrap() - 2.1).abs() < 0.01, "{tied}");
    // Its strength set as the Inspector sets it.
    let strong = json!({ "obj": rope, "component": "voxel_rope", "field": "strength", "value": 25000.0 });
    assert_eq!(done(&mut editor, &mut renderer, "field.set", strong)["changed"], true);
    let shown = done(&mut editor, &mut renderer, "obj.get", json!({ "obj": rope }));
    assert!(shown.to_string().contains("voxel_rope"), "{shown}");
    let saved = done(&mut editor, &mut renderer, "save", json!({}));
    let path = saved["saved"].as_array().unwrap().iter().filter_map(|p| p.as_str()).find(|p| !p.ends_with(".vxr")).unwrap().to_string();
    let scene = std::fs::read_to_string(dir.path().join(&path)).unwrap();
    assert!(scene.contains("[obj.voxel_rope]") && scene.contains("strength = 25000.0"), "saved:\n{scene}");
    assert_eq!(done(&mut editor, &mut renderer, "voxels.cut_rope", json!({ "obj": rope }))["cut"], true);
    let refused = ask(&mut editor, &mut renderer, "voxels.cut_rope", json!({ "obj": volume })).unwrap_err();
    assert_eq!(refused.kind, ErrorKind::WrongValue, "{refused}");
    // The setting, then the rope, taken back a step each.
    done(&mut editor, &mut renderer, "undo", json!({}));
    done(&mut editor, &mut renderer, "undo", json!({}));
    let entity = link::resolve_obj(&editor.game, &rope);
    assert!(entity.is_err() || editor.game.engine.world.get::<voxear_engine::voxel_ropes::VoxelRope>(entity.unwrap()).is_none(), "the rope is gone");
}

#[path = "../../voxear_engine/tests/support/skinned_bar.rs"]
mod skinned_bar;

#[test]
fn a_tool_makes_a_box_model_of_cubes_from_a_rigged_model_with_its_clips_and_those_beside_it() {
    let dir = hello_copy();
    // A skinned bar with a clip, and beside it a file of its name with another of the same bones: its kick
    // stepped, where the first turns smoothly. A file beside that only repeats a clip brings nothing.
    let (gltf, bin) = skinned_bar::bar();
    let stepped = gltf.replace("\"output\": 3 }", "\"output\": 3, \"interpolation\": \"STEP\" }");
    assert_ne!(stepped, gltf, "the sampler stepped");
    std::fs::write(dir.path().join("Models/Bar.gltf"), &gltf).unwrap();
    std::fs::write(dir.path().join("Models/Bar_Again.gltf"), &stepped).unwrap();
    std::fs::write(dir.path().join("Models/Bar_Same.gltf"), &gltf).unwrap();
    std::fs::write(dir.path().join("Models/Bar.bin"), bin).unwrap();
    let Some((mut renderer, mut editor)) = open(dir.path()) else { return };
    let args = json!({ "model": "Models/Bar.gltf", "cubes": 16 });
    let made = done(&mut editor, &mut renderer, "box_model.make_from_model", args);
    assert_eq!(made["asset"]["path"], "Models/Bar.boxmodel", "{made}");
    assert_eq!(made["cubes_per_metre"].as_f64().map(f64::round), Some(16.0), "{made}");
    let clips: Vec<&str> = made["clips"].as_array().unwrap().iter().filter_map(|clip| clip["name"].as_str()).collect();
    assert_eq!(clips, ["Kick", "Bar_Again"], "its own, then the one beside it, named by its file");
    let roles = made["roles"].to_string();
    assert!(roles.contains("Leg") && roles.contains("Body"), "{roles}");
    let text = std::fs::read_to_string(dir.path().join("Models/Bar.boxmodel")).unwrap();
    let model = voxear_render::BoxModel::parse(&text).unwrap();
    assert!(model.boxes().all(|(_, _, sculpted)| sculpted.voxels.is_some()), "every box sculpted from cubes");
    assert_eq!(made["eyes"], json!([]), "a bar has none");
    // Hollow, with an eye where it is told, and as it was made but for that.
    let hollow = json!({
        "model": "Models/Bar.gltf",
        "path": "Models/Bar Hollow.boxmodel",
        "cubes": 16,
        "walls": 2,
        "find_eyes": false,
        "eyes": [{ "at": [0.1, 0.9, 0.2], "size": 0.05 }],
    });
    let hollow = done(&mut editor, &mut renderer, "box_model.make_from_model", hollow);
    assert_eq!(hollow["eyes"].as_array().map(Vec::len), Some(1), "{hollow}");
    let kept = voxear_engine::box_models_from::made_from(&editor.game.content, "Models/Bar Hollow.boxmodel");
    let kept = kept.unwrap().source.settings;
    assert_eq!((kept.walls, kept.find_eyes, kept.eyes[0].at), (2, false, [0.1, 0.9, 0.2]));
    let wrong = json!({ "model": "Models/Bar.gltf", "eyes": [{ "size": 0.05 }] });
    assert!(ask(&mut editor, &mut renderer, "box_model.make_from_model", wrong).is_err(), "an eye that is nowhere");
    // Made on a thread of its own, as the Project panel's Make Box Model makes it, with no clips but its own.
    let background =
        json!({ "model": "Models/Bar.gltf", "path": "Models/Bar Fine.boxmodel", "clips": [], "background": true });
    let making = done(&mut editor, &mut renderer, "box_model.make_from_model", background);
    assert_eq!(making["making"]["path"], "Models/Bar Fine.boxmodel", "{making}");
    let mut waited = 0;
    while editor.is_making_box_models() {
        frames(&mut editor, &mut renderer, 1);
        waited += 1;
        assert!(waited < 600, "made within 600 frames");
    }
    let text = std::fs::read_to_string(dir.path().join("Models/Bar Fine.boxmodel")).unwrap();
    assert_eq!(voxear_render::BoxModel::parse(&text).unwrap().clips.len(), 1);
    let wrong = json!({ "model": "Models/Bar.boxmodel" });
    assert!(ask(&mut editor, &mut renderer, "box_model.make_from_model", wrong).is_err(), "a box model already");

    // The body's upper end given to the leg by a call, saved, and said to be changed by hand.
    let listed = done(&mut editor, &mut renderer, "box_model.bones", json!({ "asset": "Models/Bar.boxmodel" }));
    assert_eq!(listed["bones"][1]["name"], "Leg", "{listed}");
    assert_eq!((&listed["bones"][1]["parent"], &listed["bones"][1]["idle"]), (&json!("Body"), &json!(false)));
    let stroke = json!({ "asset": "Models/Bar.boxmodel", "at": [0, 1, 0], "reach": 0.2, "bone": "Leg" });
    assert_eq!(done(&mut editor, &mut renderer, "box_model.rig", stroke.clone())["changed"], true);
    assert_eq!(done(&mut editor, &mut renderer, "box_model.rig", stroke)["changed"], false, "the leg's already");
    let wrong = json!({ "asset": "Models/Bar.boxmodel", "at": [0, 1, 0], "reach": 0.2, "bone": "Wing" });
    assert!(ask(&mut editor, &mut renderer, "box_model.rig", wrong).is_err(), "no such bone");
    // Made again as it was made, but for what is given; not over what was changed by hand unless told to.
    let again = json!({
        "model": "Models/Bar.gltf",
        "again": true,
        "bones": [{ "bone": "Leg", "name": "Shin", "role": "Tail" }],
    });
    let refused = ask(&mut editor, &mut renderer, "box_model.make_from_model", again.clone());
    assert!(refused.is_err(), "changed by hand");
    let mut again = again;
    again["replace"] = json!(true);
    let made = done(&mut editor, &mut renderer, "box_model.make_from_model", again);
    assert_eq!(made["cubes_per_metre"].as_f64().map(f64::round), Some(16.0), "as coarse as it was: {made}");
    assert!(made["roles"].as_array().unwrap().contains(&json!({ "bone": "Shin", "role": "Tail" })), "{made}");
}

#[test]
fn a_tool_makes_a_voxel_print_of_a_model_and_prints_it_into_an_endless_volume_one_step_to_undo() {
    let dir = hello_copy();
    let Some((mut renderer, mut editor)) = open(dir.path()) else { return };
    // The pyramid made into voxels, at 8 a metre, solid all through.
    let args = json!({ "model": "Models/Pyramid.gltf", "voxels_per_metre": 8, "colours": 8 });
    let made = done(&mut editor, &mut renderer, "voxel_prints.make", args);
    assert_eq!(made["print"]["path"], "Models/Pyramid.voxprint", "{made}");
    assert!(made["solid"].as_u64().unwrap() > 50 && made["colours"].as_u64().unwrap() <= 8, "{made}");
    assert!(dir.path().join("Models/Pyramid.voxprint").is_file());
    let info = done(&mut editor, &mut renderer, "voxel_prints.info", json!({ "print": "Models/Pyramid.voxprint" }));
    assert_eq!(info["voxels_per_metre"], 8);
    assert_eq!(info["settings"]["fill"], "solid", "{info}");
    // Made again, finer, from what it was made with.
    let again = json!({ "print": "Models/Pyramid.voxprint", "voxels_per_metre": 16 });
    let finer = done(&mut editor, &mut renderer, "voxel_prints.make", again);
    assert!(finer["solid"].as_u64() > made["solid"].as_u64(), "{finer} against {made}");
    // Made on a thread of its own, as the Project panel's menu makes it, the editor going on meanwhile.
    let background = json!({
        "model": "Models/Pyramid.gltf",
        "path": "Models/Pyramid Coarse.voxprint",
        "voxels_per_metre": 4,
        "background": true,
    });
    let making = done(&mut editor, &mut renderer, "voxel_prints.make", background);
    assert_eq!(making["making"]["path"], "Models/Pyramid Coarse.voxprint", "{making}");
    let mut waited = 0;
    while !dir.path().join("Models/Pyramid Coarse.voxprint").is_file() || editor.is_making_prints() {
        frames(&mut editor, &mut renderer, 1);
        waited += 1;
        assert!(waited < 600, "made within 600 frames");
    }
    let coarse =
        done(&mut editor, &mut renderer, "voxel_prints.info", json!({ "print": "Models/Pyramid Coarse.voxprint" }));
    assert_eq!(coarse["voxels_per_metre"], 4, "{coarse}");
    let wrong = json!({ "model": "Scenes/Main.scene" });
    assert!(ask(&mut editor, &mut renderer, "voxel_prints.make", wrong).is_err(), "a scene is no model");
    // Printed into an endless volume, turned.
    let made = done(&mut editor, &mut renderer, "obj.create", json!({ "kind": "Empty", "name": "Voxels" }));
    let volume = made["obj"].clone();
    done(&mut editor, &mut renderer, "component.add", json!({ "obj": volume, "component": "voxel_volume" }));
    let endless = json!({ "obj": volume, "component": "voxel_volume", "field": "endless", "value": true });
    done(&mut editor, &mut renderer, "field.set", endless);
    let print = json!({ "print": "Models/Pyramid.voxprint", "at": [4.0, 2.0, 4.0], "turn": 45.0 });
    assert_eq!(done(&mut editor, &mut renderer, "voxels.print", print)["reached"], 1);
    let entity = link::resolve_obj(&editor.game, &volume).unwrap();
    let edits =
        |editor: &Editor| editor.game.engine.world.get::<voxear_render::VoxelVolume>(entity).unwrap().edits.clone();
    assert!(edits(&editor)[0].print().is_some());
    // Its ghost: where it was printed it lands in itself, and high over the hills in nothing.
    let ghost = |at: [f32; 3]| json!({ "print": "Models/Pyramid.voxprint", "at": at, "turn": 45.0, "seconds": 0.0 });
    let there = done(&mut editor, &mut renderer, "voxels.ghost", ghost([4.0, 2.0, 4.0]));
    assert_eq!(there["fits"], false, "{there}");
    assert!(there["overlap"].as_u64().unwrap() > 0, "{there}");
    assert_eq!(done(&mut editor, &mut renderer, "voxels.ghost", ghost([4.0, 6.5, 4.0]))["fits"], true);
    // Its first colour made glass: kept in its file, and the volume prints it so.
    let colour = info["settings"].clone();
    let (_, print) = editor.game.content.voxel_print("Models/Pyramid.voxprint").unwrap();
    let first = print.palette[0];
    let glass = json!({ "print": "Models/Pyramid.voxprint", "materials": [{ "colour": [first[0], first[1], first[2]], "glass": 14 }] });
    let set = done(&mut editor, &mut renderer, "voxel_prints.materials", glass);
    assert_eq!(set["materials"][0]["glass"], 14, "{set} (was {colour})");
    let info = done(&mut editor, &mut renderer, "voxel_prints.info", json!({ "print": "Models/Pyramid.voxprint" }));
    assert_eq!(info["settings"]["materials"][0]["glass"], 14, "{info}");
    let printed = edits(&editor)[0].print().cloned().unwrap();
    assert_eq!(printed.print.settings.materials.len(), 1, "printed again as it is now");
    // Made leaves instead: kept as a sway, no further than the most, and printed with a place for each step it moves at.
    let leaves = json!({ "print": "Models/Pyramid.voxprint", "materials": [{ "colour": [first[0], first[1], first[2]], "sway": 5.0 }] });
    let set = done(&mut editor, &mut renderer, "voxel_prints.materials", leaves);
    assert_eq!(set["materials"][0]["sway"], 2.0, "{set}");
    assert!(set["materials"][0].get("glass").is_some_and(|glass| glass == 0), "{set}");
    let file = std::fs::read(dir.path().join("Models/Pyramid.voxprint")).unwrap();
    let kept = voxear_render::VoxelPrint::from_bytes(&file).unwrap();
    assert_eq!(kept.settings.materials[0].sway, 2.0);
    let printed = edits(&editor)[0].print().cloned().unwrap();
    assert!(printed.print.places() > printed.print.palette.len(), "{} places", printed.print.places());
    let still = json!({ "print": "Models/Pyramid.voxprint", "materials": [{ "colour": [first[0], first[1], first[2]], "sway": 0.0 }] });
    let set = done(&mut editor, &mut renderer, "voxel_prints.materials", still);
    assert_eq!(set["materials"], json!([]), "a colour that keeps still is solid");
    assert!(
        ask(
            &mut editor,
            &mut renderer,
            "voxel_prints.materials",
            json!({ "print": "Models/Pyramid.voxprint", "materials": [{ "colour": [1, 2, 3], "sway": "lots" }] })
        )
        .is_err()
    );
    // The CPU's ray meets it over the ground, coming down on its middle.
    let down = json!({ "from": [4.0, 30.0, 4.0], "direction": [0.0, -1.0, 0.0], "obj": volume });
    let met = done(&mut editor, &mut renderer, "voxels.raycast", down);
    assert!(met["point"][1].as_f64().unwrap() > 2.2, "on the pyramid: {met}");
    let carve = json!({ "at": [6.0, 2.0, 4.0], "radius": 0.5 });
    done(&mut editor, &mut renderer, "voxels.carve", carve);
    done(&mut editor, &mut renderer, "undo", json!({}));
    assert_eq!(edits(&editor).len(), 1, "the carve taken back alone");
    frames(&mut editor, &mut renderer, 5);
    let saved = done(&mut editor, &mut renderer, "save", json!({}));
    let scene = std::fs::read_to_string(dir.path().join(saved["saved"][0].as_str().unwrap())).unwrap();
    let guid = editor.game.content.db().guid_of("Models/Pyramid.voxprint").unwrap().to_string();
    assert!(scene.contains(&format!("print = \"{guid}\"")) && scene.contains("rotation = [0.0, 45.0, 0.0]"), "{scene}");
    done(&mut editor, &mut renderer, "undo", json!({}));
    assert!(edits(&editor).is_empty(), "the print taken back");
}

#[test]
fn a_brush_carves_an_endless_voxel_volume_where_the_pointer_meets_it_and_a_tool_finds_its_ground() {
    let dir = hello_copy();
    let Some((mut renderer, mut editor)) = open(dir.path()) else { return };
    // Under the Scene view: an endless volume whose own flat ground is 20 m under the camera's feet.
    let camera = editor.scene_camera().expect("the Scene view");
    let feet = camera.position - Vec3::Y * 20.0;
    let made = done(&mut editor, &mut renderer, "obj.create", json!({ "kind": "Empty", "name": "Voxels" }));
    let volume = made["obj"].clone();
    let entity = link::resolve_obj(&editor.game, &volume).unwrap();
    done(&mut editor, &mut renderer, "component.add", json!({ "obj": volume, "component": "voxel_volume" }));
    for (field, value) in [("endless", json!(true)), ("brush", json!("Carve")), ("brush_size", json!(0.75))] {
        done(
            &mut editor,
            &mut renderer,
            "field.set",
            json!({ "obj": volume, "component": "voxel_volume", "field": field, "value": value }),
        );
    }
    let corner = feet - Vec3::Y * 2.0;
    done(&mut editor, &mut renderer, "obj.set", json!({ "obj": volume, "position": corner.to_array() }));
    editor.select(Some(entity));
    frames(&mut editor, &mut renderer, 3);

    // A tool finds the ground the brush will carve, below the camera.
    let found = done(
        &mut editor,
        &mut renderer,
        "voxels.raycast",
        json!({ "from": camera.position.to_array(), "direction": [0.0, -1.0, 0.0] }),
    );
    assert_eq!(found["obj"], volume, "{found}");
    // The volume's own ground stands about its height over its corner, 22 m under the camera, its hills either way.
    let distance = found["distance"].as_f64().unwrap();
    assert!((16.0..23.0).contains(&distance), "{found}");

    // A stroke across the ground low in the Scene view: one step to undo.
    let camera = editor.scene_camera().expect("the Scene view");
    let [x, y, w, h] = camera.rect;
    let (from, to) = ([x + w * 0.45, y + h * 0.8], [x + w * 0.55, y + h * 0.8]);
    let world = &editor.game.engine.world;
    let (origin, direction) = camera.ray(from);
    assert!(
        voxear_engine::voxel_volumes::raycast(world, origin, direction, 2000.0, Some(entity)).is_some(),
        "the ground under the stroke"
    );
    pointer_to(&mut editor, from);
    frames(&mut editor, &mut renderer, 1);
    left_button(&mut editor, true);
    frames(&mut editor, &mut renderer, 1);
    for step in 1..=8 {
        let along = step as f32 / 8.0;
        pointer_to(&mut editor, [from[0] + (to[0] - from[0]) * along, from[1]]);
        frames(&mut editor, &mut renderer, 1);
    }
    left_button(&mut editor, false);
    frames(&mut editor, &mut renderer, 2);
    let edits =
        |editor: &Editor| editor.game.engine.world.get::<voxear_render::VoxelVolume>(entity).unwrap().edits.len();
    let carved = edits(&editor);
    assert!(carved >= 3, "balls carved along the stroke: {carved}");
    assert!(editor.selected() == Some(entity), "the stroke is not a click that selects");
    done(&mut editor, &mut renderer, "undo", json!({}));
    assert_eq!(edits(&editor), 0, "the stroke taken back whole");

    // Set to Print, a click prints the print picked where the pointer meets the ground, dragging no more of it.
    let args = json!({ "model": "Models/Pyramid.gltf", "voxels_per_metre": 8 });
    done(&mut editor, &mut renderer, "voxel_prints.make", args);
    for (field, value) in [("brush", json!("Print")), ("brush_print", json!("Models/Pyramid.voxprint")), ("brush_turn", json!(30.0))] {
        let set = json!({ "obj": volume, "component": "voxel_volume", "field": field, "value": value });
        // The brush is the editor's own setting, not the scene's: it shows what it was set to.
        let answer = done(&mut editor, &mut renderer, "field.set", set);
        let shown = answer["value"].get("path").unwrap_or(&answer["value"]);
        assert_eq!(*shown, value, "{field}: {answer}");
    }
    editor.select(Some(entity));
    pointer_to(&mut editor, from);
    frames(&mut editor, &mut renderer, 1);
    left_button(&mut editor, true);
    frames(&mut editor, &mut renderer, 1);
    pointer_to(&mut editor, to);
    frames(&mut editor, &mut renderer, 1);
    left_button(&mut editor, false);
    frames(&mut editor, &mut renderer, 2);
    let printed = editor.game.engine.world.get::<voxear_render::VoxelVolume>(entity).unwrap().edits.clone();
    assert_eq!(printed.len(), 1, "one print for a click and a drag");
    assert!(printed[0].print().is_some());
    done(&mut editor, &mut renderer, "undo", json!({}));
    assert_eq!(edits(&editor), 0, "the print taken back");
}

fn pointer_to(editor: &mut Editor, [x, y]: [f32; 2]) {
    let device_id = winit::event::DeviceId::dummy();
    let position = winit::dpi::PhysicalPosition::new(f64::from(x), f64::from(y));
    editor.handle(&winit::event::WindowEvent::CursorMoved { device_id, position });
}

fn left_button(editor: &mut Editor, pressed: bool) {
    use winit::event::{ElementState, MouseButton, WindowEvent};
    let device_id = winit::event::DeviceId::dummy();
    let state = if pressed { ElementState::Pressed } else { ElementState::Released };
    editor.handle(&WindowEvent::MouseInput { device_id, state, button: MouseButton::Left });
}

#[test]
fn a_block_world_takes_blocks_from_a_tool_and_its_file_from_disk() {
    let dir = hello_copy();
    let Some((mut renderer, mut editor)) = open(dir.path()) else { return };
    let block = done(&mut editor, &mut renderer, "asset.create", json!({ "kind": "Block", "folder": "Blocks" }))["asset"].clone();
    let world = done(&mut editor, &mut renderer, "obj.create", json!({ "kind": "Empty", "name": "Blocks", "position": [0, 0, 0] }))["obj"].clone();
    done(&mut editor, &mut renderer, "component.add", json!({ "obj": world, "component": "block_world" }));
    frames(&mut editor, &mut renderer, 5);

    // Its Settings tab's fields and its Build tab's alike, whichever the Inspector shows.
    let shown = done(&mut editor, &mut renderer, "obj.get", json!({ "obj": world }));
    field(&shown, "block_world", "block_size");
    field(&shown, "block_world", "brush");

    let high = [0.5, 40.5, 0.5];
    let placed = done(&mut editor, &mut renderer, "blocks.set", json!({ "obj": world, "at": high, "block": block }));
    assert_eq!(placed["changed"], 1, "{placed}");
    let found = done(&mut editor, &mut renderer, "blocks.get", json!({ "obj": world, "at": high }));
    assert_eq!(found["block"]["path"], block["path"], "{found}");
    done(&mut editor, &mut renderer, "undo", json!({}));
    let gone = done(&mut editor, &mut renderer, "blocks.get", json!({ "obj": world, "at": high }));
    assert!(gone["block"].is_null(), "undo left the block: {gone}");
    let filled = done(
        &mut editor,
        &mut renderer,
        "blocks.fill",
        json!({ "obj": world, "from": [0.5, 40.5, 0.5], "to": [2.5, 41.5, 2.5], "block": block }),
    );
    assert_eq!(filled["changed"], 18, "{filled}");

    // Its file written by a tool is read again.
    done(&mut editor, &mut renderer, "save", json!({}));
    let data = field(&done(&mut editor, &mut renderer, "obj.get", json!({ "obj": world })), "block_world", "data")["value"]
        ["path"]
        .as_str()
        .unwrap()
        .to_string();
    let file = dir.path().join(&data);
    let mut table: toml::Table = toml::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
    table.insert("block_size".into(), toml::Value::Float(0.5));
    std::thread::sleep(Duration::from_millis(1100));
    std::fs::write(&file, toml::to_string(&table).unwrap()).unwrap();
    done(&mut editor, &mut renderer, "files.look", json!({}));
    frames(&mut editor, &mut renderer, 3);
    let shown = done(&mut editor, &mut renderer, "obj.get", json!({ "obj": world }));
    assert_eq!(field(&shown, "block_world", "block_size")["value"], 0.5, "{shown}");
}

#[test]
fn the_scene_view_turns_to_look_at_a_point() {
    let dir = hello_copy();
    let Some((mut renderer, mut editor)) = open(dir.path()) else { return };
    let set = json!({ "position": [0.0, 10.0, -10.0], "look_at": [0.0, 0.0, 0.0] });
    done(&mut editor, &mut renderer, "view.set", set);
    frames(&mut editor, &mut renderer, 2);
    let view = done(&mut editor, &mut renderer, "view.get", json!({}));
    let forward: Vec<f64> = view["forward"].as_array().unwrap().iter().map(|n| n.as_f64().unwrap()).collect();
    let wanted = [0.0, -std::f64::consts::FRAC_1_SQRT_2, std::f64::consts::FRAC_1_SQRT_2];
    assert!(forward.iter().zip(wanted).all(|(a, b)| (a - b).abs() < 1e-3), "looks along {forward:?}");
    assert_eq!(view["position"], json!([0.0, 10.0, -10.0]));
}

#[test]
fn an_editor_takes_the_link_once_the_editor_holding_it_closes() {
    let dir = hello_copy();
    let Some((mut renderer, mut first)) = open(dir.path()) else { return };
    first.serve_link(false).unwrap();
    let project = Project::open(dir.path()).unwrap();
    let mut second = Editor::open_without_memory(project, &mut renderer, LogCapture::default()).unwrap();
    assert!(second.serve_link(false).is_err(), "two editors had the link");
    frames(&mut second, &mut renderer, 3);
    assert!(!second.has_link());
    drop(first);
    let began = Instant::now();
    while !second.has_link() {
        assert!(began.elapsed() < Duration::from_secs(10), "the second editor never took the link");
        frames(&mut second, &mut renderer, 1);
        std::thread::sleep(Duration::from_millis(50));
    }
    let folder = link::link_folder(dir.path());
    let talking = std::thread::spawn(move || LinkClient::connect(&folder, link::LINK_FILE).map(|client| client.about.pid));
    while !talking.is_finished() {
        frames(&mut second, &mut renderer, 1);
    }
    assert_eq!(talking.join().unwrap().unwrap(), std::process::id());
}

/// The only test here that starts .NET, which starts once per process: a
/// `[Command]` run on the edited level has the game's services, so it puts
/// a block by its file into an open Block World, one step to undo; and
/// Add Component offers the engine's own behaviours, as Block User; and the game's own calls are made as tools.
#[test]
fn a_command_on_the_edited_level_puts_blocks_the_engines_behaviours_are_offered_and_the_games_calls_made() {
    if voxear_scripting::find_dotnet().is_none() {
        return eprintln!("skipping: needs .NET");
    }
    let dir = hello_copy();
    // With its scripts, this once.
    let hello = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../samples/Hello/voxear.toml");
    std::fs::copy(hello, dir.path().join("voxear.toml")).unwrap();
    let Some((mut renderer, mut editor)) = open(dir.path()) else { return };
    let block = done(&mut editor, &mut renderer, "asset.create", json!({ "kind": "Block", "folder": "Blocks" }))["asset"].clone();
    let world = done(&mut editor, &mut renderer, "obj.create", json!({ "kind": "Empty", "name": "Blocks" }))["obj"].clone();
    done(&mut editor, &mut renderer, "component.add", json!({ "obj": world, "component": "block_world" }));
    let tool = format!(
        "using System.Numerics;\nusing Voxear;\n\nnamespace Hello;\n\ninternal static class BlockTools\n{{\n\
         \t[Command(\"Place Test Block\")]\n\tprivate static void PlaceTestBlock()\n\t{{\n\
         \t\tBlocks.Set(new Vector3(0.5f, 40.5f, 0.5f), Block.Load(\"{}\"));\n\t}}\n}}\n",
        block["path"].as_str().unwrap()
    );
    std::fs::write(dir.path().join("Scripts/BlockTools.cs"), tool).unwrap();
    // And the game's own calls, in the same build: a process starts .NET once.
    let sign = done(
        &mut editor,
        &mut renderer,
        "obj.create",
        json!({ "kind": "Empty", "name": "Sign", "position": [0, 0, 0] }),
    )["obj"]
        .clone();
    let calls = "using System.Numerics;\nusing Voxear;\n\nnamespace Hello;\n\ninternal static class ToolCalls\n{\n\
                 \t[Call(\"tools.add\", About = \"Adds two numbers.\")]\n\
                 \tprivate static int Add(int a, int b = 1) => a + b;\n\n\
                 \t[Call(\"tools.move\", About = \"Moves an Obj.\", Changes = true)]\n\
                 \tprivate static Vector3 Move(Obj obj, Vector3 to)\n\t{\n\t\tobj.Position = to;\n\t\treturn obj.Position;\n\t}\n\n\
                 \t[Call(\"tools.playing\", When = CallWhen.Playing)]\n\tprivate static bool Playing() => true;\n}\n";
    std::fs::write(dir.path().join("Scripts/ToolCalls.cs"), calls).unwrap();
    // And items for the Project panel's and the Hierarchy's right-click menus.
    let menus = "using System.Numerics;\nusing Voxear;\n\nnamespace Hello;\n\ninternal static class MenuTools\n{\n\
                 \tprivate static string last = string.Empty;\n\n\
                 \t[ProjectMenuItem(\"Tools/Note Scene\")]\n\
                 \tprivate static void NoteScene(Ref<SceneAsset> scene)\n\t{\n\t\tlast = scene.Path;\n\t}\n\n\
                 \t[Call(\"tools.last_scene\")]\n\tprivate static string LastScene() => last;\n\n\
                 \t[ObjMenuItem(\"Tools/Raise\")]\n\
                 \tprivate static void Raise(Obj obj)\n\t{\n\t\tobj.Position += new Vector3(0f, 1f, 0f);\n\t}\n\n\
                 \t[ObjMenuItem<Spinner>(\"Spin Faster\")]\n\
                 \tprivate static void SpinFaster(Obj obj)\n\t{\n\t}\n}\n";
    std::fs::write(dir.path().join("Scripts/MenuTools.cs"), menus).unwrap();
    let built = done(&mut editor, &mut renderer, "scripts.build", json!({}));
    assert_eq!(built["ok"], true, "{built}");

    let components = done(&mut editor, &mut renderer, "components", json!({}));
    let offered: Vec<&str> = components["components"].as_array().unwrap().iter().filter_map(|c| c["component"].as_str()).collect();
    assert!(offered.contains(&"Voxear.BlockUser"), "{offered:?}");
    let user = done(&mut editor, &mut renderer, "obj.create", json!({ "kind": "Empty", "name": "Player" }))["obj"].clone();
    done(&mut editor, &mut renderer, "component.add", json!({ "obj": user, "component": "Voxear.BlockUser" }));

    let commands = done(&mut editor, &mut renderer, "commands", json!({}));
    let id = commands["commands"].as_array().unwrap().iter().find(|c| c["title"] == "Place Test Block").unwrap()["id"].clone();
    let undo = done(&mut editor, &mut renderer, "editor.state", json!({}))["undo"].as_u64().unwrap();
    done(&mut editor, &mut renderer, "command.run", json!({ "id": id }));
    let at = json!({ "obj": world, "at": [0.5, 40.5, 0.5] });
    let began = Instant::now();
    while done(&mut editor, &mut renderer, "blocks.get", at.clone())["block"].is_null() {
        assert!(began.elapsed() < Duration::from_secs(300), "the command put no block: {:?}", editor.play_error());
        frames(&mut editor, &mut renderer, 1);
    }
    assert_eq!(done(&mut editor, &mut renderer, "blocks.get", at.clone())["block"]["path"], block["path"]);
    assert_eq!(done(&mut editor, &mut renderer, "editor.state", json!({}))["undo"].as_u64().unwrap(), undo + 1);
    done(&mut editor, &mut renderer, "undo", json!({}));
    assert!(done(&mut editor, &mut renderer, "blocks.get", at)["block"].is_null(), "one undo takes the block back");

    // The project's own [Call] methods: listed with their arguments and called by name, directly or through
    // game.call; one that changes the level is one step to undo, and one only for play is refused while editing.
    let listed = done(&mut editor, &mut renderer, "game.calls", json!({}));
    let add =
        listed["calls"].as_array().unwrap().iter().find(|call| call["name"] == "tools.add").expect("listed").clone();
    assert_eq!(add["about"], "Adds two numbers.");
    assert_eq!(
        add["args"],
        json!([
            { "name": "a", "kind": "whole", "type": "Int32", "required": true },
            { "name": "b", "kind": "whole", "type": "Int32", "required": false },
        ])
    );
    let moves = listed["calls"].as_array().unwrap().iter().find(|call| call["name"] == "tools.move").unwrap().clone();
    assert_eq!((moves["changes"].clone(), moves["args"][0]["kind"].clone()), (json!(true), json!("obj")));

    // Through game.call, and by its own name, its default taken where an argument is left out.
    let summed =
        done(&mut editor, &mut renderer, "game.call", json!({ "name": "tools.add", "args": { "a": 2, "b": 3 } }));
    assert_eq!(summed["result"], 5);
    assert_eq!(done(&mut editor, &mut renderer, "tools.add", json!({ "a": 4 }))["result"], 5);
    let wrong = ask(&mut editor, &mut renderer, "tools.add", json!({})).unwrap_err();
    assert!(wrong.message.contains("`a` is missing"), "{}", wrong.message);

    // A change, given the Obj as tools name it: one step to undo.
    let undo = done(&mut editor, &mut renderer, "editor.state", json!({}))["undo"].as_u64().unwrap();
    let moved = done(&mut editor, &mut renderer, "tools.move", json!({ "obj": sign, "to": [3, 1, 2] }));
    assert_eq!(moved["result"], json!([3, 1, 2]));
    assert_eq!(done(&mut editor, &mut renderer, "obj.get", json!({ "obj": sign }))["position"], json!([3.0, 1.0, 2.0]));
    assert_eq!(done(&mut editor, &mut renderer, "editor.state", json!({}))["undo"].as_u64().unwrap(), undo + 1);
    done(&mut editor, &mut renderer, "undo", json!({}));
    assert_eq!(done(&mut editor, &mut renderer, "obj.get", json!({ "obj": sign }))["position"], json!([0.0, 0.0, 0.0]));

    // One for play alone is refused while editing, and a call the game has not is said to be none.
    let refused = ask(&mut editor, &mut renderer, "tools.playing", json!({})).unwrap_err();
    assert!(refused.message.contains("only while the game plays"), "{}", refused.message);
    let none = ask(&mut editor, &mut renderer, "game.call", json!({ "name": "tools.none" })).unwrap_err();
    assert_eq!(none.kind, ErrorKind::NoSuchCall);

    // The scripts' menu items: a Project one on scenes alone, an Obj one on every Obj, and one on a script's Objs.
    let paths = |answer: serde_json::Value| -> Vec<String> {
        answer["items"].as_array().unwrap().iter().map(|item| item["path"].as_str().unwrap().to_string()).collect()
    };
    let on_scene = done(&mut editor, &mut renderer, "menu.items", json!({ "asset": "Scenes/Day.scene" }));
    assert_eq!(paths(on_scene), ["Tools/Note Scene"]);
    let on_prefab = done(&mut editor, &mut renderer, "menu.items", json!({ "asset": "Prefabs/Lamp.prefab" }));
    assert!(paths(on_prefab).is_empty(), "a scene's item is not on a prefab");
    assert_eq!(paths(done(&mut editor, &mut renderer, "menu.items", json!({ "obj": sign }))), ["Tools/Raise"]);
    let spun = done(&mut editor, &mut renderer, "obj.create", json!({ "kind": "Empty", "name": "Spun" }));
    let spun = spun["obj"].clone();
    done(&mut editor, &mut renderer, "component.add", json!({ "obj": spun, "component": "Hello.Spinner" }));
    let spinner = done(&mut editor, &mut renderer, "menu.items", json!({ "obj": spun }));
    assert_eq!(paths(spinner), ["Tools/Raise", "Spin Faster"], "with the Spinner script, its item too");

    // Run on an Obj: one step to undo. Run on a file: given its path.
    let undo = done(&mut editor, &mut renderer, "editor.state", json!({}))["undo"].as_u64().unwrap();
    done(&mut editor, &mut renderer, "menu.run", json!({ "path": "Tools/Raise", "obj": sign }));
    assert_eq!(done(&mut editor, &mut renderer, "obj.get", json!({ "obj": sign }))["position"], json!([0.0, 1.0, 0.0]));
    assert_eq!(done(&mut editor, &mut renderer, "editor.state", json!({}))["undo"].as_u64().unwrap(), undo + 1);
    done(&mut editor, &mut renderer, "menu.run", json!({ "path": "Tools/Note Scene", "asset": "Scenes/Day.scene" }));
    assert_eq!(done(&mut editor, &mut renderer, "tools.last_scene", json!({}))["result"], "Scenes/Day.scene");
    let missing = ask(&mut editor, &mut renderer, "menu.run", json!({ "path": "Spin Faster", "obj": sign }));
    let missing = missing.unwrap_err();
    assert!(missing.message.contains("no script's menu item"), "{}", missing.message);

    // In the Hierarchy's right-click menu, the scripts' items in their submenu.
    let row = hierarchy_row_of(&editor.ui, "Sign").expect("the Sign's row");
    let [x, y, w, h] = editor.ui.rect(row);
    editor.ui.pointer_move(x + w / 2.0, y + h / 2.0);
    editor.ui.pointer_secondary(true);
    editor.ui.pointer_secondary(false);
    frames(&mut editor, &mut renderer, 1);
    let tools = menu_item_of(&editor.ui, "Tools").expect("the scripts' submenu");
    let [x, y, w, h] = editor.ui.rect(tools);
    editor.ui.pointer_move(x + w / 2.0, y + h / 2.0);
    frames(&mut editor, &mut renderer, 1);
    let raise = menu_item_of(&editor.ui, "Raise").expect("its item");
    assert!(menu_item_of(&editor.ui, "Spin Faster").is_none(), "not on an Obj without a Spinner");
    let [x, y, w, h] = editor.ui.rect(raise);
    editor.ui.pointer_move(x + w / 2.0, y + h / 2.0);
    editor.ui.pointer_button(true);
    editor.ui.pointer_button(false);
    frames(&mut editor, &mut renderer, 2);
    assert_eq!(done(&mut editor, &mut renderer, "obj.get", json!({ "obj": sign }))["position"], json!([0.0, 2.0, 0.0]));
}

/// The Hierarchy's row showing `name`.
fn hierarchy_row_of(ui: &voxear_ui::Ui, name: &str) -> Option<voxear_ui::NodeId> {
    let tree = ui.find(ui.root(), "hierarchy-tree")?;
    let mut rows = Vec::new();
    with_class_of(ui, tree, "list-row", &mut rows);
    rows.into_iter().find(|&row| texts_of(ui, row).iter().any(|text| text == name))
}

/// The open menu's item, or a submenu's, saying `label`.
fn menu_item_of(ui: &voxear_ui::Ui, label: &str) -> Option<voxear_ui::NodeId> {
    let mut items = Vec::new();
    with_class_of(ui, ui.root(), "menu-item", &mut items);
    items.into_iter().find(|&item| ui.children(item).iter().any(|&part| ui.text(part) == label))
}

fn with_class_of(ui: &voxear_ui::Ui, node: voxear_ui::NodeId, class: &str, out: &mut Vec<voxear_ui::NodeId>) {
    if ui.has_class(node, class) && ui.is_visible(node) {
        out.push(node);
    }
    for child in ui.children(node) {
        with_class_of(ui, child, class, out);
    }
}

fn texts_of(ui: &voxear_ui::Ui, node: voxear_ui::NodeId) -> Vec<String> {
    let mut found = vec![ui.text(node)];
    for child in ui.children(node) {
        found.extend(texts_of(ui, child));
    }
    found
}

#[test]
fn a_tool_profiles_a_generator_node_by_node_the_slowest_first() {
    let dir = hello_copy();
    let Some((mut renderer, mut editor)) = open(dir.path()) else { return };
    let made = done(&mut editor, &mut renderer, "asset.create", json!({ "kind": "World Generator" }));
    let asset = made["asset"].clone();
    let path = dir.path().join(asset["path"].as_str().unwrap());
    let started = done(&mut editor, &mut renderer, "generator.profile", json!({ "asset": asset, "on": true }));
    assert_eq!((started["on"].as_bool(), started["nodes"].as_array().map(Vec::len)), (Some(true), Some(0)));
    // Its ground made while counting, as a world streaming from it would make it.
    let world = voxear_terrain::generate::WorldGen::parse(&std::fs::read_to_string(&path).unwrap()).unwrap();
    let xs: Vec<f32> = (0..2048).map(|at| at as f32 * 3.0).collect();
    let mut heights = vec![0.0; xs.len()];
    world.heights(&xs, &xs, &mut heights);
    let stopped = done(&mut editor, &mut renderer, "generator.profile", json!({ "asset": asset, "on": false }));
    assert_eq!(stopped["on"].as_bool(), Some(false));
    let nodes = stopped["nodes"].as_array().unwrap();
    assert!(!nodes.is_empty(), "{stopped}");
    let ms: Vec<f64> = nodes.iter().map(|node| node["ms"].as_f64().unwrap()).collect();
    assert!(ms.windows(2).all(|pair| pair[0] >= pair[1]), "slowest first: {ms:?}");
    let shares: f64 = nodes.iter().map(|node| node["share"].as_f64().unwrap()).sum();
    assert!((shares - 1.0).abs() < 1e-6 && nodes.iter().all(|node| node["places"].as_u64() >= Some(2048)));
    assert!(nodes.iter().all(|node| !node["title"].as_str().unwrap().is_empty()));
    // Stopped, the times stay to be read.
    let again = done(&mut editor, &mut renderer, "generator.profile", json!({ "asset": asset }));
    assert_eq!(again["nodes"], stopped["nodes"]);
}

#[test]
fn a_tool_adds_changes_and_takes_out_a_graphs_comments_and_a_world_without_land_is_told_so() {
    let dir = hello_copy();
    let Some((mut renderer, mut editor)) = open(dir.path()) else { return };
    let made = done(&mut editor, &mut renderer, "asset.create", json!({ "kind": "World Generator" }));
    let asset = made["asset"].clone();
    let path = asset["path"].as_str().unwrap().to_string();
    let file = dir.path().join(&path);
    let comments = |editor: &mut Editor, renderer: &mut Renderer| {
        done(editor, renderer, "graph.comments", json!({ "asset": asset }))["comments"].as_array().unwrap().clone()
    };
    assert!(comments(&mut editor, &mut renderer).is_empty());

    // Not open in its panel: written into its file. Round two of its nodes, it frames them.
    let added = done(
        &mut editor,
        &mut renderer,
        "graph.comment.add",
        json!({ "asset": asset, "title": "Hills", "text": "Two noises", "around": [1, 2] }),
    );
    assert_eq!(added["comment"], 1);
    let listed = comments(&mut editor, &mut renderer);
    assert_eq!((listed[0]["title"].as_str(), listed[0]["text"].as_str()), (Some("Hills"), Some("Two noises")));
    let size = listed[0]["size"].as_array().unwrap();
    assert!(size[0].as_f64().unwrap() >= 160.0, "{listed:?}");
    let text = std::fs::read_to_string(&file).unwrap();
    assert!(text.contains("[[comments]]") && text.contains("Hills"), "{text}");

    let set = json!({ "asset": asset, "comment": 1, "title": "Rolling hills", "at": [-500, -400], "size": [400, 300] });
    assert_eq!(done(&mut editor, &mut renderer, "graph.comment.set", set)["changed"], true);
    let listed = comments(&mut editor, &mut renderer);
    assert_eq!(listed[0]["at"], json!([-500.0, -400.0]));
    assert_eq!(listed[0]["title"], "Rolling hills");
    let missing = ask(&mut editor, &mut renderer, "graph.comment.remove", json!({ "asset": asset, "comment": 7 }));
    assert!(missing.is_err(), "{missing:?}");
    let not_a_graph = ask(&mut editor, &mut renderer, "graph.comments", json!({ "asset": "voxear.toml" }));
    assert!(not_a_graph.is_err());

    // Open in its panel: changed there, a step to undo, and saved as the panel saves.
    assert!(editor.open_generator(&path));
    frames(&mut editor, &mut renderer, 2);
    done(&mut editor, &mut renderer, "graph.comment.add", json!({ "asset": asset, "title": "Seas" }));
    frames(&mut editor, &mut renderer, 2);
    let drawn = editor.generator().drawn().unwrap().comments.clone();
    assert_eq!(drawn.iter().map(|comment| comment.title.as_str()).collect::<Vec<_>>(), ["Rolling hills", "Seas"]);
    assert!(std::fs::read_to_string(&file).unwrap().contains("Seas"), "saved");
    done(&mut editor, &mut renderer, "undo", json!({}));
    frames(&mut editor, &mut renderer, 2);
    assert_eq!(comments(&mut editor, &mut renderer).len(), 1);
    done(&mut editor, &mut renderer, "graph.comment.remove", json!({ "asset": asset, "comment": 1 }));
    frames(&mut editor, &mut renderer, 2);
    assert!(comments(&mut editor, &mut renderer).is_empty());
    assert!(!std::fs::read_to_string(&file).unwrap().contains("[[comments]]"));

    // A Block World with no land laid in: nothing to write, and why.
    let world =
        done(&mut editor, &mut renderer, "obj.create", json!({ "kind": "Empty", "name": "Blocks" }))["obj"].clone();
    done(&mut editor, &mut renderer, "component.add", json!({ "obj": world, "component": "block_world" }));
    let refused = ask(&mut editor, &mut renderer, "block_world.write_land", json!({ "obj": world }));
    let error = refused.expect_err("nothing to write");
    assert!(error.to_string().contains("not written"), "{error}");
}

#[test]
fn a_tool_reads_and_sets_the_world_quality_by_preset_number_and_for_this_machine() {
    use voxear_terrain::{MachineBudget, WorldBudget, WorldQuality};
    let dir = hello_copy();
    let Some((mut renderer, mut editor)) = open(dir.path()) else { return };
    let now = done(&mut editor, &mut renderer, "world_quality.get", json!({}));
    assert_eq!((now["quality"].as_str(), now["machine"].as_bool()), (Some("high"), Some(false)), "{now}");
    // A preset, then a detail after it: Custom, written into voxear.toml and taken up at once.
    let set = done(&mut editor, &mut renderer, "world_quality.set", json!({ "quality": "ultra", "plant_detail": 2.0 }));
    assert_eq!(
        (set["quality"].as_str(), set["near_detail"].as_f64(), set["plant_detail"].as_f64()),
        (Some("custom"), Some(1.5), Some(2.0))
    );
    let ultra = WorldQuality::Ultra.budget().unwrap();
    let custom = WorldBudget { quality: WorldQuality::Custom, plant_detail: 2.0, ..ultra };
    assert_eq!(WorldBudget::of(&editor.game.engine.world), custom);
    assert_eq!(Project::open(dir.path()).unwrap().file.world, custom, "voxear.toml has it");
    // For this machine: its own beside the saves, the project's left as it is.
    let saves = tempfile::tempdir().unwrap();
    let file = saves.path().join(voxear_terrain::budget::MACHINE_FILE);
    MachineBudget::open(&mut editor.game.engine.world, custom, Some(file.clone()));
    let low = done(&mut editor, &mut renderer, "world_quality.set", json!({ "machine": true, "quality": "low" }));
    assert_eq!(
        (low["quality"].as_str(), low["machine"].as_bool(), low["project"]["quality"].as_str()),
        (Some("low"), Some(true), Some("custom"))
    );
    assert!(std::fs::read_to_string(&file).unwrap().contains("quality = \"low\""));
    assert_eq!(Project::open(dir.path()).unwrap().file.world, custom, "the project's as it was");
    // Forgotten: the project's back.
    let back = done(&mut editor, &mut renderer, "world_quality.set", json!({ "machine": false }));
    assert_eq!((back["quality"].as_str(), back["machine"].as_bool()), (Some("custom"), Some(false)));
    assert!(!file.exists());
    let kind = |answer: Answer| answer.unwrap_err().kind;
    assert_eq!(
        kind(ask(&mut editor, &mut renderer, "world_quality.set", json!({ "quality": "epic" }))),
        ErrorKind::BadArguments
    );
}

#[test]
fn tools_name_and_copy_the_scenes_lighting_and_write_a_look_packs_shader() {
    let dir = hello_copy();
    let print = "struct Print\n{\n    [Property, Range(2, 16)] float steps = 6.0;\n    \
                 [Property, Color] float3 paper = float3(1.0, 1.0, 1.0);\n}\n\
                 float3 look(Print print, LookInput input)\n{\n    \
                 return floor(input.color * print.steps) / print.steps * print.paper;\n}\n";
    std::fs::create_dir_all(dir.path().join("Shaders")).unwrap();
    std::fs::write(dir.path().join("Shaders/Print.shader"), print).unwrap();
    std::fs::create_dir_all(dir.path().join("Looks")).unwrap();
    std::fs::write(dir.path().join("Looks/Printed.lookpack"), "description = \"Printed.\"\n").unwrap();
    let Some((mut renderer, mut editor)) = open(dir.path()) else { return };

    // The scene lit by built-in lighting, then by a copy of it, then by its own again.
    let lit = done(&mut editor, &mut renderer, "lighting.scene", json!({ "lighting": "builtin:golden_hour" }));
    assert_eq!(lit["lighting"], "builtin:golden_hour", "{lit}");
    assert!(ask(&mut editor, &mut renderer, "lighting.scene", json!({ "lighting": "Scenes/Day.scene" })).is_err());
    let copied = done(&mut editor, &mut renderer, "lighting.copy", json!({}));
    let named = copied["lighting"].as_str().unwrap_or_default().to_string();
    assert!(named.starts_with("Lighting/") && copied["changeable"] == true, "{copied}");
    assert!(std::fs::read_to_string(dir.path().join(&named)).unwrap().contains("golden_hour"));
    let own = done(&mut editor, &mut renderer, "lighting.scene", json!({ "lighting": null }));
    assert!(own["own"] == true, "{own}");

    // A pack's settings, its look shader and that shader's property, each written as its Inspector page does.
    let pack = json!({ "path": "Looks/Printed.lookpack" });
    let read = done(&mut editor, &mut renderer, "look_pack.get", json!({ "pack": pack }));
    let shaders = read["shaders"].as_array().unwrap();
    assert!(shaders.iter().any(|shader| shader["shader"] == "Shaders/Print.shader"), "{read}");
    let set = |path: &str, value: serde_json::Value| json!({ "pack": pack, "path": path, "value": value });
    done(&mut editor, &mut renderer, "look_pack.set", set("water.murk", json!(3)));
    done(&mut editor, &mut renderer, "look_pack.set", set("shader.shader", json!("Shaders/Print.shader")));
    let read = done(&mut editor, &mut renderer, "look_pack.set", set("shader.steps", json!(4)));
    assert_eq!(read["settings"]["shader"]["steps"], 4, "{read}");
    assert_eq!(read["settings"]["water"]["murk"], 3, "{read}");
    assert!(ask(&mut editor, &mut renderer, "look_pack.set", set("shader.ink", json!(1))).is_err(), "no such property");
    assert!(ask(&mut editor, &mut renderer, "look_pack.set", set("weather.kind", json!("rain"))).is_err());
    let text = std::fs::read_to_string(dir.path().join("Looks/Printed.lookpack")).unwrap();
    assert!(!text.contains("ink") && text.contains("steps = 4"), "left as it was after a refusal: {text}");
    done(&mut editor, &mut renderer, "look_pack.set", set("shader.shader", json!(null)));
    let text = std::fs::read_to_string(dir.path().join("Looks/Printed.lookpack")).unwrap();
    assert!(!text.contains("shader") && text.contains("Printed."), "the shader taken off: {text}");
}

#[test]
fn a_portal_shows_a_row_for_each_named_layer_it_lets_through() {
    let dir = hello_copy();
    let Some((mut renderer, mut editor)) = open(dir.path()) else { return };
    let gate =
        done(&mut editor, &mut renderer, "obj.create", json!({ "kind": "Empty", "name": "Gate" }))["obj"].clone();
    done(&mut editor, &mut renderer, "component.add", json!({ "obj": gate, "component": "portal" }));
    let shown = done(&mut editor, &mut renderer, "obj.get", json!({ "obj": gate }));
    assert_eq!(field(&shown, "portal", "passes.Default")["value"], true, "every layer goes through: {shown}");
    let set = json!({ "obj": gate, "component": "portal", "field": "passes.Default", "value": false });
    done(&mut editor, &mut renderer, "field.set", set);
    let entity = link::resolve_obj(&editor.game, &gate).unwrap();
    let portal = *editor.game.engine.world.get::<voxear_render::Portal>(entity).unwrap();
    assert_eq!(portal.passes & 1, 0, "Default's Objs no longer go through");
    assert_ne!(portal.passes, 0, "the other layers' still do");
    let shown = done(&mut editor, &mut renderer, "obj.get", json!({ "obj": gate }));
    assert_eq!(field(&shown, "portal", "passes.Default")["value"], false, "{shown}");
}

#[test]
fn a_portals_view_distance_is_the_projects_or_its_own_and_a_tool_sets_both() {
    use voxear_render::portals::PortalQuality;
    let dir = hello_copy();
    let Some((mut renderer, mut editor)) = open(dir.path()) else { return };
    let gate =
        done(&mut editor, &mut renderer, "obj.create", json!({ "kind": "Empty", "name": "Gate" }))["obj"].clone();
    done(&mut editor, &mut renderer, "component.add", json!({ "obj": gate, "component": "portal" }));
    let shown = done(&mut editor, &mut renderer, "obj.get", json!({ "obj": gate }));
    assert_eq!(field(&shown, "portal", "view_distance")["value"], "Project", "{shown}");

    // Its own starts at the project's, and is then its own.
    let own = json!({ "obj": gate, "component": "portal", "field": "view_distance", "value": "Own" });
    done(&mut editor, &mut renderer, "field.set", own);
    let shown = done(&mut editor, &mut renderer, "obj.get", json!({ "obj": gate }));
    assert_eq!(field(&shown, "portal", "view_distance#2")["value"], 96.0, "{shown}");
    let set = json!({ "obj": gate, "component": "portal", "field": "view_distance#2", "value": 200.0 });
    done(&mut editor, &mut renderer, "field.set", set);
    let entity = link::resolve_obj(&editor.game, &gate).unwrap();
    let portal = *editor.game.engine.world.get::<voxear_render::Portal>(entity).unwrap();
    assert_eq!(portal.view_distance, Some(200.0));

    // The project's, written to voxear.toml and in effect at once.
    let changed =
        done(&mut editor, &mut renderer, "project.set", json!({ "key": "portals.view_distance", "value": 64.0 }));
    assert_eq!(changed["value"], 64.0);
    let file = std::fs::read_to_string(dir.path().join("voxear.toml")).unwrap();
    assert!(file.contains("[portals]") && file.contains("view_distance = 64"), "{file}");
    let quality = editor.game.engine.world.resource::<PortalQuality>().copied().unwrap();
    assert_eq!(quality.view_distance, 64.0);
    assert_eq!(Project::open(dir.path()).unwrap().file.portals.view_distance, 64.0, "read back from the file");
    let wrong = json!({ "key": "portals.view_distance", "value": -3.0 });
    assert_eq!(ask(&mut editor, &mut renderer, "project.set", wrong).unwrap_err().kind, ErrorKind::WrongValue);
}

#[test]
fn a_tool_puts_an_obj_inside_another_while_editing_and_while_playing() {
    let dir = hello_copy();
    // A level of its own, of a deck with a boat and a rider and a shore beside it, with no behaviours to play.
    let (deck, shore) = ("0b0a7d1e2f3a4b5c6d7e8f9a0b1c2d3e", "1c1b8e2f3a4b5c6d7e8f9a0b1c2d3e4f");
    let write = |path: &str, text: &str| std::fs::write(dir.path().join(path), text).unwrap();
    write(
        "Scenes/Deck.scene",
        "format = 1\n\n[[obj]]\nid = 1\nname = \"Boat\"\nposition = [2.0, 0.5, 1.0]\nrotation = [0.0, 40.0, 0.0]\n\n[[obj]]\nid = 2\nname = \"Rider\"\nposition = [0.0, 1.0, 0.0]\n",
    );
    write("Scenes/Deck.scene.meta", &format!("guid = \"{deck}\"\n"));
    write("Scenes/Shore.scene", "format = 1\n\n[[obj]]\nid = 1\nname = \"Dock\"\n");
    write("Scenes/Shore.scene.meta", &format!("guid = \"{shore}\"\n"));
    write(
        "Levels/Harbour.level",
        "format = 1\n\n[[scene]]\nscene = \"Scenes/Shore.scene\"\n\n[[scene]]\nscene = \"Scenes/Deck.scene\"\n",
    );
    let settings = dir.path().join("voxear.toml");
    let project = std::fs::read_to_string(&settings).unwrap();
    std::fs::write(&settings, project.replace("Levels/Day.level", "Levels/Harbour.level")).unwrap();
    let Some((mut renderer, mut editor)) = open(dir.path()) else { return };
    let (rider, boat) = (json!({ "scene": deck, "path": "2" }), json!({ "scene": deck, "path": "1" }));
    let dock = json!({ "scene": shore, "path": "1" });
    let entity = |editor: &Editor, obj: &Value| link::resolve_obj(&editor.game, obj).unwrap();
    let placed =
        |editor: &Editor, obj: &Value| voxear_scene::world_matrix(&editor.game.engine.world, entity(editor, obj));
    let parent = |editor: &Editor, obj: &Value| {
        editor.game.engine.world.get::<voxear_scene::Parent>(entity(editor, obj)).map(|parent| parent.0)
    };

    // While editing, as the Hierarchy moves it, one step to undo.
    let was = placed(&editor, &rider);
    let moved = done(&mut editor, &mut renderer, "obj.parent", json!({ "obj": rider, "parent": boat }));
    assert_eq!(moved["changed"], true);
    assert_eq!(parent(&editor, &rider), Some(entity(&editor, &boat)));
    assert!(placed(&editor, &rider).abs_diff_eq(was, 1e-4), "kept where it is in the world");
    let refused = ask(&mut editor, &mut renderer, "obj.parent", json!({ "obj": boat, "parent": rider }));
    assert!(refused.is_err_and(|error| error.message.contains("inside itself")), "a loop is refused");
    done(&mut editor, &mut renderer, "undo", json!({}));
    assert_eq!(parent(&editor, &rider), None, "undone");

    // While playing, as a script's Obj.SetParent: into another scene is refused, aboard is not.
    done(&mut editor, &mut renderer, "play", json!({}));
    let refused = ask(&mut editor, &mut renderer, "obj.parent", json!({ "obj": rider, "parent": dock }));
    assert!(refused.is_err_and(|error| error.message.contains("stays in its scene")), "into another scene");
    let moved =
        done(&mut editor, &mut renderer, "obj.parent", json!({ "obj": rider, "parent": boat, "keep_world": true }));
    assert_eq!(moved["changed"], true);
    assert_eq!(parent(&editor, &rider), Some(entity(&editor, &boat)));
    assert!(editor.game.engine.world.has::<voxear_engine::Reparented>(entity(&editor, &rider)), "for a save");
    let off = done(&mut editor, &mut renderer, "obj.parent", json!({ "obj": rider }));
    assert_eq!((off["changed"].clone(), parent(&editor, &rider)), (json!(true), None), "back at the top");
    editor.stop(&mut renderer);
}

#[test]
fn a_dimension_opens_beside_the_level_in_a_view_of_its_own_and_saves_with_its_settings() {
    let dir = hello_copy();
    let Some((mut renderer, mut editor)) = open(dir.path()) else { return };
    let state = done(&mut editor, &mut renderer, "editor.state", json!({}));
    let scenes: Vec<String> =
        state["scenes"].as_array().unwrap().iter().map(|scene| scene["path"].as_str().unwrap().to_string()).collect();
    let level =
        || scenes.iter().map(|scene| std::fs::read_to_string(dir.path().join(scene)).unwrap()).collect::<String>();
    let made = done(&mut editor, &mut renderer, "dimension.create", json!({ "kind": "caves" }));
    let file = made["asset"]["path"].as_str().unwrap().to_string();
    assert_eq!(file, "Dimensions/New Dimension.dimension");
    let id =
        done(&mut editor, &mut renderer, "dimension.make", json!({ "dimension": file }))["dimension"].as_u64().unwrap();
    assert!(id > 0, "a dimension of its own");
    frames(&mut editor, &mut renderer, 2);
    let listed = done(&mut editor, &mut renderer, "dimension.list", json!({}));
    assert_eq!(listed["shown"], id, "the Scene view shows the dimension made");
    let dimensions = listed["dimensions"].as_array().unwrap();
    assert_eq!(dimensions.len(), 2, "{listed}");
    let caves = &dimensions[1];
    assert_eq!(
        (caves["kind"].as_str(), caves["sky"].as_bool(), caves["saved"].as_bool()),
        (Some("caves"), Some(false), Some(true))
    );
    assert_eq!(caves["objs"][0]["name"], "Way Back", "its file's Portal");
    assert!(
        dimensions[0]["objs"].as_array().unwrap().iter().all(|obj| obj["name"] != "Way Back"),
        "not in the level's"
    );

    // A new Obj made while the Scene view shows it goes into its file, which keeps its settings as it saves.
    done(&mut editor, &mut renderer, "obj.create", json!({ "kind": "Cube", "name": "Stalagmite" }));
    frames(&mut editor, &mut renderer, 1);
    done(&mut editor, &mut renderer, "save", json!({}));
    let text = std::fs::read_to_string(dir.path().join(&file)).unwrap();
    assert!(text.contains("Stalagmite") && text.contains("[dimension]") && text.contains("kind = \"caves\""), "{text}");
    let saved = level();
    assert!(
        !saved.contains("Stalagmite") && !saved.contains("Way Back"),
        "the level's scenes took the dimension's Objs"
    );

    // Back in the level's, a Portal there leads into the dimension's Way Back: picked, never a name in a string.
    assert_eq!(done(&mut editor, &mut renderer, "dimension.show", json!({ "dimension": 0 }))["shown"], 0);
    let gate = done(&mut editor, &mut renderer, "obj.create", json!({ "kind": "Cube", "name": "Gate" }))["obj"].clone();
    done(&mut editor, &mut renderer, "component.add", json!({ "obj": gate, "component": "portal" }));
    let choices =
        done(&mut editor, &mut renderer, "field.choices", json!({ "obj": gate, "component": "portal", "field": "to" }));
    assert!(choices.to_string().contains("Way Back · New Dimension"), "{choices}");
    let into = json!({ "dimension": file, "obj": 1 });
    let set = done(
        &mut editor,
        &mut renderer,
        "field.set",
        json!({ "obj": gate, "component": "portal", "field": "to", "value": into }),
    );
    assert_eq!(set["value"], json!({ "dimension": file, "obj": "1" }), "a tool reads it back as it gave it");
    done(&mut editor, &mut renderer, "save", json!({}));
    let saved = level();
    assert!(saved.contains("into") && saved.contains("Dimensions/New Dimension.dimension"), "{saved}");

    // Going through shows the far Portal in its dimension; the Scene view kept its place in each.
    let gate = link::resolve_obj(&editor.game, &gate).unwrap();
    let far = editor.go_through(gate, &mut renderer).unwrap();
    assert_eq!(editor.scene_dimension().0 as u64, id);
    assert_eq!(editor.selected(), Some(far));
    // Selecting an Obj of the level's shows the level's again.
    let gate = link::obj_ref(&editor.game, gate);
    done(&mut editor, &mut renderer, "select", json!({ "objs": [gate] }));
    assert_eq!(editor.scene_dimension().0, 0);

    // An Obj moved into it goes into its file; letting it go with edits waiting needs `discard`.
    let lamp =
        done(&mut editor, &mut renderer, "obj.create", json!({ "kind": "Point Light", "name": "Lantern" }))["obj"]
            .clone();
    done(
        &mut editor,
        &mut renderer,
        "obj.move_to_dimension",
        json!({ "obj": lamp, "dimension": id, "at": [0.0, 2.0, 3.0] }),
    );
    let listed = done(&mut editor, &mut renderer, "dimension.list", json!({}));
    assert!(listed["dimensions"][1]["objs"].to_string().contains("Lantern"), "{listed}");
    let refused = ask(&mut editor, &mut renderer, "dimension.let_go", json!({ "dimension": id }));
    assert_eq!(refused.unwrap_err().kind, ErrorKind::UnsavedConflict);
    done(&mut editor, &mut renderer, "dimension.let_go", json!({ "dimension": id, "discard": true }));
    frames(&mut editor, &mut renderer, 1);
    let listed = done(&mut editor, &mut renderer, "dimension.list", json!({}));
    assert_eq!((listed["dimensions"].as_array().unwrap().len(), listed["shown"].as_u64()), (1, Some(0)), "{listed}");
}

/// Keeps the window's picture as `name` where `VOXEAR_TEST_OUTPUT` says.
fn shot(renderer: &mut Renderer, name: &str) {
    let Ok(dir) = std::env::var("VOXEAR_TEST_OUTPUT") else { return };
    let (width, height, pixels) = renderer.read_pixels().unwrap();
    image::RgbaImage::from_raw(width, height, pixels).unwrap().save(Path::new(&dir).join(name)).unwrap();
}

/// A level of rolling hills without end with a small dungeon every 240 m or
/// so, each in a dimension of its own.
fn dungeons_project() -> tempfile::TempDir {
    use voxear_terrain::{
        blocks::{
            file::BlockFile,
            generate::{BlockEndless, BlockGenerate},
        },
        generate::Preset,
    };
    let dir = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).unwrap();
    let mut file = BlockFile { block_size: 1.0, ..BlockFile::default() };
    file.generate = Some(BlockGenerate {
        world: Some("Worlds/Hills.worldgen".into()),
        bottom: -60,
        caves: 0.0,
        endless: Some(BlockEndless { distance: 70.0, far: 0.0, ..BlockEndless::default() }),
        structures: vec!["Structures/Dungeon.structure".into()],
        ..BlockGenerate::default()
    });
    let structure = "ground = \"leave\"\n\n[placement]\nspacing = 240.0\nseparation = 60.0\nchance = 1.0\non = \"land\"\n\
                     height = [0.0, 500.0]\nslope = 60.0\n\n[dungeon]\nsize = \"small\"\nfloors = [2, 2]\n\n\
                     [dungeon.blocks]\nstone = \"Blocks/Temple Stone.block\"\nlight = \"Blocks/Fire.block\"\n";
    let scene =
        "format = 1\n\n[[obj]]\nid = 1\nname = \"Hills\"\n[obj.block_world]\ndata = \"Blocks/Hills.blockworld\"\n";
    let files = [
        ("voxear.toml", "[project]\nname = \"Dungeons\"\nstart_level = \"Levels/Main.level\"\n".to_string()),
        ("Levels/Main.level", "format = 1\n[[scene]]\nscene = \"Scenes/Hills.scene\"\n".into()),
        ("Scenes/Hills.scene", scene.into()),
        ("Blocks/Hills.blockworld", file.to_text()),
        ("Structures/Dungeon.structure", structure.into()),
        ("Blocks/Temple Stone.block", "color = [0.62, 0.58, 0.5]\n".into()),
        ("Blocks/Fire.block", "color = [1.0, 0.62, 0.25]\nlight = 15\n".into()),
        ("Worlds/Hills.worldgen", Preset::RollingHills.world().to_text()),
    ];
    for (path, text) in files {
        let path = dir.path().join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    dir
}

#[test]
fn a_tool_finds_the_water_of_an_endless_voxel_volumes_rivers_and_turns_its_sea_off() {
    let starters = voxear_terrain::generate::starters();
    let hills = starters.iter().find(|starter| starter.name == "Rolling Hills").unwrap().world(7, 1.0);
    assert!(hills.has_rivers());
    // A river at least 0.8 m deep, near the world's middle.
    let (mut xs, mut zs) = (Vec::new(), Vec::new());
    for i in 0..160 * 160 {
        xs.push((i % 160) as f32 * 8.0 - 640.0);
        zs.push((i / 160) as f32 * 8.0 - 640.0);
    }
    let (water, _) = hills.water(&xs, &zs).expect("its water");
    let mut heights = vec![0.0; xs.len()];
    hills.heights(&xs, &zs, &mut heights);
    let river = (0..xs.len())
        .filter(|&i| water[i] - heights[i] > 0.8)
        .min_by(|&a, &b| xs[a].hypot(zs[a]).total_cmp(&xs[b].hypot(zs[b])))
        .expect("a river");
    let (x, z, top) = (xs[river], zs[river], 24.0 + water[river] - heights[river]);
    let dir = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).unwrap();
    let scene = format!(
        "format = 1\n\n[[obj]]\nid = 1\nname = \"Ground\"\n[obj.voxel_volume]\nsize = [16.0, 48.0, 16.0]\n\
         endless = true\ngenerator = \"Worlds/Hills.worldgen\"\ngenerator_floor = {}\n",
        heights[river] - 24.0
    );
    let files = [
        ("voxear.toml", "[project]\nname = \"Rivers\"\nstart_level = \"Levels/Main.level\"\n".to_string()),
        ("Levels/Main.level", "format = 1\n[[scene]]\nscene = \"Scenes/Ground.scene\"\n".into()),
        ("Scenes/Ground.scene", scene),
        ("Worlds/Hills.worldgen", hills.to_text()),
    ];
    for (path, text) in files {
        let path = dir.path().join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    let Some((mut renderer, mut editor)) = open(dir.path()) else { return };
    frames(&mut editor, &mut renderer, 2);
    let found = done(&mut editor, &mut renderer, "voxels.water_at", json!({ "at": [x, 24.2, z] }));
    assert!(!found["obj"].is_null(), "{found}");
    let height = found["height"].as_f64().unwrap() as f32;
    assert!((height - top).abs() < 0.15, "its surface at {height}, not {top}: {found}");
    assert_eq!(found["current"].as_array().map(Vec::len), Some(3), "{found}");
    let none = done(&mut editor, &mut renderer, "voxels.water_at", json!({ "at": [x, 10.0, z] }));
    assert!(none["obj"].is_null() && none["height"].is_null(), "deep under the bed: {none}");
    // Its generator's sea is on until a tool turns it off.
    let volume = found["obj"].clone();
    let entity = link::resolve_obj(&editor.game, &volume).unwrap();
    let sea = |editor: &Editor| editor.game.engine.world.get::<voxear_render::VoxelVolume>(entity).unwrap().sea;
    assert!(sea(&editor));
    let off = json!({ "obj": volume, "component": "voxel_volume", "field": "sea", "value": false });
    done(&mut editor, &mut renderer, "field.set", off);
    assert!(!sea(&editor), "the sea turned off");
    let source = editor.game.engine.world.get::<voxear_engine::voxel_volumes::VoxelVolumeSource>(entity).unwrap();
    assert!(!source.0.sea, "and its scene writes it so");
    // Its rivers voxels of water until drawn smooth, by the look's name.
    let look = |editor: &Editor| editor.game.engine.world.get::<voxear_render::VoxelVolume>(entity).unwrap().water;
    assert_eq!(look(&editor), voxear_render::VoxelWaterLook::Voxels);
    let smooth = json!({ "obj": volume, "component": "voxel_volume", "field": "water", "value": "Smooth" });
    done(&mut editor, &mut renderer, "field.set", smooth);
    assert_eq!(look(&editor), voxear_render::VoxelWaterLook::Smooth);
    let source = editor.game.engine.world.get::<voxear_engine::voxel_volumes::VoxelVolumeSource>(entity).unwrap();
    assert_eq!(source.0.water, voxear_render::VoxelWaterLook::Smooth, "and its scene writes it so");
}

#[test]
fn a_dungeons_gate_opens_its_dimension_in_the_editor_and_its_way_out_goes_back() {
    let dir = dungeons_project();
    let Some((mut renderer, mut editor)) = open(dir.path()) else { return };
    let found = done(&mut editor, &mut renderer, "dungeon.layouts", json!({ "near": [0.0, 0.0, 0.0], "reach": 800.0 }));
    let first = &found["dungeons"][0];
    assert_eq!(
        (first["place"].as_str(), first["dimension"].is_null(), first["stage"].as_u64()),
        (Some("own_dimension"), true, Some(0))
    );
    let entrance: Vec<f32> =
        first["entrance"]["at"].as_array().unwrap().iter().map(|v| v.as_f64().unwrap() as f32).collect();

    // Looked at from over its entrance, its gate stands in the editor too, with Open Dungeon.
    let camera = editor.scene_view_cameras()[0].1;
    let over = voxear_core::math::Vec3::new(entrance[0], entrance[1] + 12.0, entrance[2] - 16.0);
    editor.game.engine.world.get_mut::<voxear_scene::Transform>(camera).unwrap().position = over;
    let by = voxear_core::math::Vec3::new(entrance[0], entrance[1], entrance[2]);
    let gate = (0..240).find_map(|_| {
        frames(&mut editor, &mut renderer, 1);
        let world = &editor.game.engine.world;
        let gates =
            world.query_ref::<(voxear_ecs::Entity, &voxear_scene::Transform, &voxear_engine::dungeons::DungeonGate)>();
        let near = gates.into_iter().filter(|(_, placed, _)| placed.position.distance(by) < 40.0);
        near.map(|(entity, ..)| entity).next()
    });
    let gate = gate.expect("a Portal stands in the dungeon's gate");
    let gate_ref = link::obj_ref(&editor.game, gate);
    let opened = done(&mut editor, &mut renderer, "dungeon.open", json!({ "obj": gate_ref }));
    let id = opened["dimension"].as_u64().unwrap();
    assert_eq!(editor.scene_dimension().0 as u64, id, "the Scene view shows the dungeon");
    frames(&mut editor, &mut renderer, 2);
    let listed = done(&mut editor, &mut renderer, "dimension.list", json!({}));
    let dungeon = &listed["dimensions"][1];
    assert_eq!((dungeon["kind"].as_str(), dungeon["saved"].as_bool()), (Some("dungeon"), Some(false)), "{listed}");
    frames(&mut editor, &mut renderer, 90);
    shot(&mut renderer, "dimension-dungeon.png");
    let names = dungeon["objs"].to_string();
    assert!(names.contains("Way Out") && names.contains("Dungeon"), "{names}");
    let found = done(&mut editor, &mut renderer, "dungeon.layouts", json!({ "near": entrance, "reach": 64.0 }));
    assert!(found["dungeons"].as_array().unwrap().iter().any(|d| d["dimension"].as_u64() == Some(id)), "{found}");

    // Its way out leads back to the gate, in the level's.
    let way_out = link::resolve_obj(&editor.game, &opened["way_out"]).unwrap();
    assert_eq!(editor.go_through(way_out, &mut renderer).unwrap(), gate);
    assert_eq!(editor.scene_dimension().0, 0);
    frames(&mut editor, &mut renderer, 90);
    shot(&mut renderer, "dimension-gate.png");
    // Saving leaves the dungeon's Objs out of the level's file.
    done(&mut editor, &mut renderer, "save", json!({}));
    let level = std::fs::read_to_string(dir.path().join("Scenes/Hills.scene")).unwrap();
    assert!(!level.contains("Way Out") && !level.contains("Dungeon"), "{level}");
    done(&mut editor, &mut renderer, "dimension.let_go", json!({ "dimension": id }));
    let listed = done(&mut editor, &mut renderer, "dimension.list", json!({}));
    assert_eq!(listed["dimensions"].as_array().unwrap().len(), 1, "{listed}");
}

#[test]
fn a_tool_makes_an_animation_graph_and_drives_an_animators_parameters_and_states() {
    let dir = hello_copy();
    let Some((mut renderer, mut editor)) = open(dir.path()) else { return };
    let made = done(&mut editor, &mut renderer, "asset.create", json!({ "kind": "Animation Graph", "folder": "Graphs" }));
    let graph = made["asset"].clone();
    let path = graph["path"].as_str().unwrap().to_string();
    assert!(path.ends_with(".animgraph"), "{path}");
    let read = done(&mut editor, &mut renderer, "animation_graph.get", json!({ "asset": graph }));
    assert_eq!(read["graph"]["parameter"][0]["name"], "Speed", "the new graph's own speed: {read}");
    assert_eq!(read["problems"], json!([]));

    // Written whole with a state more, a transition to it, and one to a state it lacks.
    let mut written = read["graph"].clone();
    written["layer"][0]["state"] = json!([
        { "name": "Idle", "transition": [{ "to": "Moving", "when": [{ "parameter": "Speed", "test": "above", "value": 0.5 }] }] },
        { "name": "Moving", "transition": [{ "to": "Flying" }] },
    ]);
    let set = done(&mut editor, &mut renderer, "animation_graph.set", json!({ "asset": graph, "graph": written }));
    assert_eq!(set["problems"].as_array().unwrap().len(), 1, "the state it lacks: {set}");
    let text = std::fs::read_to_string(dir.path().join(&path)).unwrap();
    assert!(text.contains("to = \"Moving\""), "written to its file:\n{text}");

    let obj = done(&mut editor, &mut renderer, "obj.create", json!({ "kind": "Empty", "name": "Guard" }))["obj"].clone();
    done(&mut editor, &mut renderer, "component.add", json!({ "obj": obj, "component": "animator" }));
    let args = json!({ "obj": obj, "component": "animator", "field": "graph", "value": path });
    done(&mut editor, &mut renderer, "field.set", args);
    frames(&mut editor, &mut renderer, 3);
    let got = done(&mut editor, &mut renderer, "animator.get", json!({ "obj": obj }));
    assert_eq!(got["read"], true, "{got}");
    assert_eq!(got["parameters"][0]["value"], 0.0);
    done(&mut editor, &mut renderer, "animator.set", json!({ "obj": obj, "parameter": "Speed", "value": 2.5 }));
    let got = done(&mut editor, &mut renderer, "animator.get", json!({ "obj": obj }));
    assert_eq!(got["parameters"][0]["value"], 2.5);
    let field = field(&done(&mut editor, &mut renderer, "obj.get", json!({ "obj": obj })), "animator", "parameters.Speed")["value"].clone();
    assert_eq!(field, 2.5, "the Inspector shows it too");
    done(&mut editor, &mut renderer, "animator.go_to", json!({ "obj": obj, "state": "Moving" }));
    let got = done(&mut editor, &mut renderer, "animator.get", json!({ "obj": obj }));
    assert_eq!(got["layers"][0]["state"], "Moving");
    let refused = ask(&mut editor, &mut renderer, "animator.go_to", json!({ "obj": obj, "state": "Flying" }));
    assert!(refused.is_err(), "no such state");
}

/// A skinned triangle bound to one bone, "Root", with a blend shape, "Lean",
/// that moves its top corner a metre along X: `Lean.gltf` and its `Lean.bin`.
fn leaning_triangle(folder: &Path) {
    let mut bin = Vec::new();
    let mut floats = |values: &[f32]| values.iter().for_each(|v| bin.extend_from_slice(&v.to_le_bytes()));
    floats(&[0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0]);
    floats(&[0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0]);
    floats(&[1.0, 0.0, 0.0, 0.0].repeat(3));
    floats(&[1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0]);
    bin.extend(std::iter::repeat_n(0u8, 24));
    let view = |offset: usize, length: usize| json!({ "buffer": 0, "byteOffset": offset, "byteLength": length });
    let gltf = json!({
        "asset": { "version": "2.0" },
        "buffers": [{ "uri": "Lean.bin", "byteLength": bin.len() }],
        "bufferViews": [view(0, 36), view(36, 36), view(72, 48), view(120, 64), view(184, 24)],
        "accessors": [
            { "bufferView": 0, "componentType": 5126, "count": 3, "type": "VEC3", "min": [0, 0, 0], "max": [1, 1, 0] },
            { "bufferView": 1, "componentType": 5126, "count": 3, "type": "VEC3", "min": [0, 0, 0], "max": [1, 0, 0] },
            { "bufferView": 2, "componentType": 5126, "count": 3, "type": "VEC4" },
            { "bufferView": 3, "componentType": 5126, "count": 1, "type": "MAT4" },
            { "bufferView": 4, "componentType": 5123, "count": 3, "type": "VEC4" }
        ],
        "meshes": [{
            "primitives": [{ "attributes": { "POSITION": 0, "JOINTS_0": 4, "WEIGHTS_0": 2 }, "targets": [{ "POSITION": 1 }] }],
            "extras": { "targetNames": ["Lean"] }
        }],
        "skins": [{ "joints": [0], "inverseBindMatrices": 3 }],
        "nodes": [{ "name": "Root" }, { "name": "Triangle", "mesh": 0, "skin": 0 }],
        "scenes": [{ "nodes": [0, 1] }]
    });
    std::fs::create_dir_all(folder).unwrap();
    std::fs::write(folder.join("Lean.bin"), bin).unwrap();
    std::fs::write(folder.join("Lean.gltf"), serde_json::to_vec(&gltf).unwrap()).unwrap();
}

#[test]
fn a_tool_reads_and_sets_the_blend_shapes_an_obj_wears_one_step_to_undo() {
    let dir = hello_copy();
    leaning_triangle(&dir.path().join("Models"));
    let Some((mut renderer, mut editor)) = open(dir.path()) else { return };
    // A model made to animate is placed with a Model Renderer.
    let obj = done(&mut editor, &mut renderer, "obj.create", json!({ "model": "Models/Lean.gltf" }))["obj"].clone();
    frames(&mut editor, &mut renderer, 3);
    let got = done(&mut editor, &mut renderer, "blend_shapes.get", json!({ "obj": obj }));
    assert_eq!(got["shapes"], json!([{ "name": "Lean", "weight": 0.0 }]), "{got}");

    let set = done(&mut editor, &mut renderer, "blend_shapes.set", json!({ "obj": obj, "shape": "Lean", "weight": 0.5 }));
    assert_eq!((set["weight"].as_f64(), set["changed"].as_bool()), (Some(0.5), Some(true)), "{set}");
    let shown = done(&mut editor, &mut renderer, "obj.get", json!({ "obj": obj }));
    assert_eq!(field(&shown, "model", "shapes.Lean")["value"], 0.5, "the Inspector shows it");
    let entity = link::resolve_obj(&editor.game, &obj).unwrap();
    let worn = |editor: &Editor| editor.game.engine.world.get::<voxear_render::BlendShapes>(entity).map(|w| w.weight("Lean"));
    assert_eq!(worn(&editor), Some(0.5), "worn");
    frames(&mut editor, &mut renderer, 2);
    let refused = ask(&mut editor, &mut renderer, "blend_shapes.set", json!({ "obj": obj, "shape": "Frown", "weight": 1 }));
    assert!(refused.is_err(), "no such shape");

    done(&mut editor, &mut renderer, "undo", json!({}));
    assert_eq!(worn(&editor).unwrap_or(0.0), 0.0, "taken back");
    done(&mut editor, &mut renderer, "redo", json!({}));
    assert_eq!(worn(&editor), Some(0.5), "and again");
    let args = json!({ "obj": obj, "component": "model", "field": "shapes.Lean", "value": 1.0 });
    done(&mut editor, &mut renderer, "field.set", args);
    assert_eq!(worn(&editor), Some(1.0), "set as a field too");
}
