//! The Box Maker window: opened from a model's menu in the Project
//! panel, filled in, and made as its fields say. Skips itself without a GPU.

use voxear_core::logging::LogCapture;
use voxear_engine::Project;
use voxear_render::{BoxModel, Renderer, RendererSettings};
use voxear_ui::{Key, Modifiers, NodeId, Ui};
use winit::event::WindowEvent;

const SIZE: (u32, u32) = (1280, 800);

/// A copy of Hello, inside the repository, without its scripts, which the
/// editor would otherwise build.
fn hello_copy() -> tempfile::TempDir {
    fn copy(from: &std::path::Path, to: &std::path::Path) {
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
    copy(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../samples/Hello"), dir.path());
    let file = dir.path().join("voxear.toml");
    let project = std::fs::read_to_string(&file).unwrap();
    let kept: Vec<&str> = project.lines().filter(|line| !line.starts_with("scripts")).collect();
    std::fs::write(&file, kept.join("\n")).unwrap();
    dir
}

fn frame(editor: &mut voxear_editor::Editor, renderer: &mut Renderer) {
    editor.update(renderer, SIZE, 1.0, 1.0 / 60.0).unwrap();
}

fn with_class(ui: &Ui, node: NodeId, class: &str, found: &mut Vec<NodeId>) {
    if ui.has_class(node, class) {
        found.push(node);
    }
    for child in ui.children(node) {
        with_class(ui, child, class, found);
    }
}

/// The Project panel's tile named `name`.
fn tile(ui: &Ui, name: &str) -> Option<NodeId> {
    let mut names = Vec::new();
    with_class(ui, ui.root(), "tile-name", &mut names);
    let label = names.into_iter().find(|&n| ui.is_visible(n) && ui.text(n) == name)?;
    ui.parent(label)
}

fn menu_item(ui: &Ui, label: &str) -> Option<NodeId> {
    let mut items = Vec::new();
    with_class(ui, ui.root(), "menu-item", &mut items);
    items.into_iter().find(|&item| ui.children(item).iter().any(|&part| ui.text(part) == label))
}

fn point_at(ui: &mut Ui, node: NodeId) {
    let [x, y, w, h] = ui.rect(node);
    ui.pointer_move(x + w / 2.0, y + h / 2.0);
}

#[path = "../../voxear_engine/tests/support/skinned_bar.rs"]
mod skinned_bar;

fn click(ui: &mut Ui, node: NodeId) {
    let [x, y, w, h] = ui.rect(node);
    ui.pointer_move(x + w / 2.0, y + h / 2.0);
    ui.pointer_button(true);
    ui.pointer_button(false);
}

fn left_button(editor: &mut voxear_editor::Editor, pressed: bool) {
    use winit::event::{ElementState, MouseButton, WindowEvent};
    let device_id = winit::event::DeviceId::dummy();
    let state = if pressed { ElementState::Pressed } else { ElementState::Released };
    editor.handle(&WindowEvent::MouseInput { device_id, state, button: MouseButton::Left });
}

/// Writes what the renderer last drew to `name` in `VOXEAR_TEST_OUTPUT`, when set.
fn shot(renderer: &mut Renderer, name: &str) {
    let Ok(dir) = std::env::var("VOXEAR_TEST_OUTPUT") else { return };
    let (width, height, pixels) = renderer.read_pixels().unwrap();
    let file = std::fs::File::create(std::path::Path::new(&dir).join(name)).unwrap();
    let mut encoder = png::Encoder::new(file, width, height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.write_header().unwrap().write_image_data(&pixels).unwrap();
}

/// Picks an option of a dropdown, as the pointer would.
fn choose(editor: &mut voxear_editor::Editor, renderer: &mut Renderer, dropdown: NodeId, option: usize) {
    click(&mut editor.ui, dropdown);
    frame(editor, renderer);
    let mut options = Vec::new();
    with_class(&editor.ui, editor.ui.root(), "dropdown-option", &mut options);
    click(&mut editor.ui, options[option]);
    frame(editor, renderer);
}

/// Scrolls whatever holds `node` until it shows near the top, as a hand scrolls down to it.
fn scroll_to(editor: &mut voxear_editor::Editor, renderer: &mut Renderer, node: NodeId) {
    let mut at = editor.ui.parent(node);
    while let Some(parent) = at {
        if editor.ui.scroll_max(parent)[1] > 0.0 {
            let ([_, top, _, _], [_, y, _, _]) = (editor.ui.rect(parent), editor.ui.rect(node));
            let [x, now] = editor.ui.scroll_offset(parent);
            editor.ui.set_scroll(parent, [x, (now + y - top - 120.0).max(0.0)]);
            frame(editor, renderer);
            return;
        }
        at = editor.ui.parent(parent);
    }
}

/// Opens a folder of the Project panel, as a double click on its tile does.
fn open_folder(editor: &mut voxear_editor::Editor, renderer: &mut Renderer, name: &str) {
    let folder = tile(&editor.ui, name).unwrap_or_else(|| panic!("a tile for {name}"));
    let [x, y, w, h] = editor.ui.rect(folder);
    editor.ui.pointer_move(x + w / 2.0, y + h / 2.0);
    for _ in 0..2 {
        editor.ui.pointer_button(true);
        editor.ui.pointer_button(false);
    }
    frame(editor, renderer);
}

/// Types `text` in a field in place of what it has.
fn type_in(editor: &mut voxear_editor::Editor, renderer: &mut Renderer, field: NodeId, text: &str) {
    editor.ui.focus(field);
    editor.ui.set_modifiers(Modifiers { shift: false, control: true });
    editor.ui.key_down(Key::Char('a'));
    editor.ui.set_modifiers(Modifiers::default());
    editor.ui.text_input(text);
    frame(editor, renderer);
    editor.ui.blur();
    frame(editor, renderer);
}

fn find(editor: &voxear_editor::Editor, name: &str) -> NodeId {
    editor.ui.find(editor.ui.root(), name).unwrap_or_else(|| panic!("no {name}"))
}

/// Frames until `done`, or a failure once it has had long enough.
fn wait(editor: &mut voxear_editor::Editor, renderer: &mut Renderer, done: impl Fn(&voxear_editor::Editor) -> bool) {
    let started = std::time::Instant::now();
    while !done(editor) {
        frame(editor, renderer);
        assert!(
            started.elapsed().as_secs() < 60,
            "within a minute: {}",
            editor.ui.text(find(editor, "box-make-status"))
        );
    }
    frame(editor, renderer);
}

/// Hello with a skinned bar in its Models, open in the editor.
fn bar_project(renderer: &mut Renderer) -> (tempfile::TempDir, voxear_editor::Editor) {
    let project = hello_copy();
    let (gltf, bin) = skinned_bar::bar();
    std::fs::write(project.path().join("Models/Bar.gltf"), gltf).unwrap();
    std::fs::write(project.path().join("Models/Bar.bin"), bin).unwrap();
    let opened = Project::open(project.path()).unwrap();
    let mut editor = voxear_editor::Editor::open_without_memory(opened, renderer, LogCapture::default()).unwrap();
    frame(&mut editor, renderer);
    (project, editor)
}

/// Frames until the window has read the model it is open on and shows it.
fn read_in(editor: &mut voxear_editor::Editor, renderer: &mut Renderer) {
    frame(editor, renderer);
    wait(editor, renderer, |editor| editor.ui.text(find(editor, "box-make-status")).is_empty());
    frame(editor, renderer);
}

/// Presses Make and waits for what it makes.
fn make(editor: &mut voxear_editor::Editor, renderer: &mut Renderer) {
    let button = find(editor, "box-make");
    scroll_to(editor, renderer, button);
    click(&mut editor.ui, button);
    frame(editor, renderer);
    wait(editor, renderer, |editor| !editor.is_making_box_models());
}

fn read(dir: &std::path::Path, file: &str) -> BoxModel {
    BoxModel::parse(&std::fs::read_to_string(dir.join(file)).unwrap()).unwrap()
}

#[test]
fn a_bone_is_renamed_in_the_window_and_a_model_changed_by_hand_is_replaced_only_when_asked_twice() {
    let Ok(mut renderer) = Renderer::new_offscreen(SIZE.0, SIZE.1, &RendererSettings::default()) else {
        return eprintln!("skipping: no usable GPU");
    };
    let (project, mut editor) = bar_project(&mut renderer);
    editor.open_box_make("Models/Bar.gltf");
    read_in(&mut editor, &mut renderer);

    // The first bone not changed yet is offered; the other is picked in its place, and renamed.
    let add = find(&editor, "box-make-add-bone");
    scroll_to(&mut editor, &mut renderer, add);
    click(&mut editor.ui, add);
    for _ in 0..2 {
        frame(&mut editor, &mut renderer);
    }
    let bone = find(&editor, "box-make-change-0");
    choose(&mut editor, &mut renderer, bone, 1);
    frame(&mut editor, &mut renderer);
    let name = find(&editor, "box-make-name-0");
    scroll_to(&mut editor, &mut renderer, name);
    type_in(&mut editor, &mut renderer, name, "Shin");
    shot(&mut renderer, "make_box_model_bones.png");
    make(&mut editor, &mut renderer);
    let made = read(project.path(), "Models/Bar.boxmodel");
    assert_eq!(made.bones.iter().map(|bone| bone.name.as_str()).collect::<Vec<_>>(), ["Body", "Shin"]);

    // The editor opened anew knows how it was made, from the model or from the box model.
    drop(editor);
    let opened = Project::open(project.path()).unwrap();
    let mut editor = voxear_editor::Editor::open_without_memory(opened, &mut renderer, LogCapture::default()).unwrap();
    for from in ["Models/Bar.gltf", "Models/Bar.boxmodel"] {
        editor.open_box_make(from);
        read_in(&mut editor, &mut renderer);
        let changes = editor.box_make().source().unwrap().settings.bones;
        assert_eq!((changes[0].bone.as_str(), changes[0].name.as_deref()), ("Leg", Some("Shin")), "{from}");
    }

    // Changed by hand, Make says so and makes nothing; pressed again, it does.
    let mut changed = made.clone();
    changed.bones[1].pivot.x += 1.0;
    changed.changed_by_hand();
    std::fs::write(project.path().join("Models/Bar.boxmodel"), changed.to_text()).unwrap();
    make(&mut editor, &mut renderer);
    assert_eq!(read(project.path(), "Models/Bar.boxmodel"), changed);
    let said = editor.ui.text(find(&editor, "box-make-status")).to_string();
    assert!(said.contains("changed by hand"), "{said}");
    assert_eq!(editor.ui.text(find(&editor, "box-make")), "Replace");
    make(&mut editor, &mut renderer);
    assert_eq!(read(project.path(), "Models/Bar.boxmodel"), made);
}

#[test]
fn a_stroke_in_rig_gives_cubes_to_the_bone_picked_in_the_pose_a_clip_has() {
    use voxear_core::math::Vec3;
    use voxear_editor::{
        model_panel::{Mode, RigTool},
        model_view::Picked,
    };
    let Ok(mut renderer) = Renderer::new_offscreen(SIZE.0, SIZE.1, &RendererSettings::default()) else {
        return eprintln!("skipping: no usable GPU");
    };
    let (project, mut editor) = bar_project(&mut renderer);
    editor.open_box_make("Models/Bar.gltf");
    read_in(&mut editor, &mut renderer);
    make(&mut editor, &mut renderer);
    assert!(editor.open_model("Models/Bar.boxmodel"));
    for _ in 0..3 {
        frame(&mut editor, &mut renderer);
    }
    let made = editor.model_window().model().unwrap().clone();
    let leg = made.find_bone("Leg").unwrap();
    editor.set_model_mode(Mode::Rig);
    // At the end of the Kick, the leg out in front.
    editor.model_window_mut().set_time(1.0);
    for _ in 0..5 {
        frame(&mut editor, &mut renderer);
    }
    shot(&mut renderer, "model_window_rig.png");
    let press = |editor: &mut voxear_editor::Editor, renderer: &mut Renderer, at: Vec3| {
        let (x, y) = editor.model_window().view().point(&editor.ui, at).expect("in view");
        editor.ui.pointer_move(x, y);
        frame(editor, renderer);
        editor.ui.pointer_button(true);
        frame(editor, renderer);
        editor.ui.pointer_button(false);
        for _ in 0..3 {
            frame(editor, renderer);
        }
    };
    // Pick takes the bone of the foot, where the clip has it, off where it is at rest.
    editor.set_model_rig_tool(RigTool::Pick);
    let foot = Vec3::new(0.0, 0.5, 0.45);
    press(&mut editor, &mut renderer, foot);
    assert_eq!(editor.model_window().picked(), Some(Picked::Bone(leg)));

    // Give, on the body's top: a cube of it goes with the leg, and is saved so; undone, it is as it was made.
    editor.set_model_rig_tool(RigTool::Give);
    press(&mut editor, &mut renderer, Vec3::new(0.0, 0.95, 0.1));
    let given = editor.model_window().model().unwrap().clone();
    assert_ne!(given.bones, made.bones);
    assert!(given.made_from.as_ref().unwrap().changed);
    assert_eq!(read(project.path(), "Models/Bar.boxmodel"), given);
    shot(&mut renderer, "model_window_rig_given.png");
    editor.set_model_rig_weights(true);
    for _ in 0..3 {
        frame(&mut editor, &mut renderer);
    }
    shot(&mut renderer, "model_window_rig_weights.png");
    // The bone picked is who cubes go to: Delete does not take it out.
    editor.model_window_mut().delete_picked();
    assert_eq!(editor.model_window().model(), Some(&given));
    assert!(editor.model_window_mut().undo());
    frame(&mut editor, &mut renderer);
    assert_eq!(editor.model_window().model(), Some(&made));
}

#[test]
fn the_window_opens_from_a_models_menu_filled_in_and_makes_what_its_fields_say() {
    let Ok(mut renderer) = Renderer::new_offscreen(SIZE.0, SIZE.1, &RendererSettings::default()) else {
        return eprintln!("skipping: no usable GPU");
    };
    let project = hello_copy();
    let dir = project.path().to_path_buf();
    // A bar with a hat, a mesh of its own, and beside it a file of another clip.
    let (gltf, bin) = skinned_bar::shaped_bar();
    let hatted = skinned_bar::painted(&gltf)
        .replace(
            "{ \"name\": \"Leg\" }",
            "{ \"name\": \"Leg\" }, { \"name\": \"Hat\", \"mesh\": 0, \"scale\": [1.5, 0.1, 1.5] }",
        )
        .replace("\"nodes\": [0, 1] }]", "\"nodes\": [0, 1, 3] }]");
    let stepped = gltf.replace("\"output\": 3 }", "\"output\": 3, \"interpolation\": \"STEP\" }");
    std::fs::write(dir.join("Models/Bar.gltf"), hatted).unwrap();
    let blue = voxear_render::Sheet::filled(2, 2, [10, 10, 200, 255]);
    std::fs::write(dir.join("Models/Blue Coat.png"), blue.to_png().unwrap()).unwrap();
    let grey = voxear_render::Sheet::filled(2, 2, [90, 90, 90, 255]);
    std::fs::write(dir.join("Models/Grey Coat.png"), grey.to_png().unwrap()).unwrap();
    std::fs::write(dir.join("Models/Bar_Again.gltf"), stepped).unwrap();
    std::fs::write(dir.join("Models/Bar.bin"), bin).unwrap();
    let mut editor =
        voxear_editor::Editor::open_without_memory(Project::open(&dir).unwrap(), &mut renderer, LogCapture::default())
            .unwrap();
    for _ in 0..2 {
        frame(&mut editor, &mut renderer);
    }

    open_folder(&mut editor, &mut renderer, "Models");
    let bar = tile(&editor.ui, "Bar").or_else(|| tile(&editor.ui, "Bar.gltf")).expect("the bar's tile");
    point_at(&mut editor.ui, bar);
    editor.ui.pointer_secondary(true);
    editor.ui.pointer_secondary(false);
    frame(&mut editor, &mut renderer);
    let item = menu_item(&editor.ui, "Make Box Model…").expect("Make Box Model in a model's menu");
    click(&mut editor.ui, item);
    frame(&mut editor, &mut renderer);
    read_in(&mut editor, &mut renderer);

    // Filled in: Make alone makes the usual box model, with the clips beside it.
    let source = editor.box_make().source().unwrap();
    assert_eq!((source.settings.cubes, source.settings.colours, source.clips.len()), (32, 32, 1));
    assert!(source.settings.items.is_empty() && source.settings.leave_out.is_empty());
    assert_eq!(editor.ui.text(find(&editor, "box-make-path")), "Models/Bar.boxmodel");
    assert_eq!(editor.ui.text(find(&editor, "box-make")), "Make");
    shot(&mut renderer, "make_box_model.png");

    // Made part Tall and kept Fat for its Obj to wear, then every shape kept.
    let tall = find(&editor, "box-make-weight-Tall");
    scroll_to(&mut editor, &mut renderer, tall);
    type_in(&mut editor, &mut renderer, tall, "0.5");
    frame(&mut editor, &mut renderer);
    let live = find(&editor, "box-make-live-Fat");
    scroll_to(&mut editor, &mut renderer, live);
    click(&mut editor.ui, live);
    for _ in 0..2 {
        frame(&mut editor, &mut renderer);
    }
    let settings = editor.box_make().source().unwrap().settings;
    assert_eq!(settings.shapes, [voxear_render::ShapeWorn { name: "Tall".into(), weight: 0.5 }]);
    assert_eq!(settings.live_shapes, ["Fat"]);
    shot(&mut renderer, "make_box_model_shapes.png");
    let all = find(&editor, "box-make-all-live");
    scroll_to(&mut editor, &mut renderer, all);
    click(&mut editor.ui, all);
    for _ in 0..2 {
        frame(&mut editor, &mut renderer);
    }
    assert_eq!(editor.box_make().source().unwrap().settings.live_shapes, ["Tall", "Fat"]);

    // Another skin says what it wants, and is a picture beside the model once made.
    let add = find(&editor, "box-make-add-skin");
    scroll_to(&mut editor, &mut renderer, add);
    click(&mut editor.ui, add);
    for _ in 0..2 {
        frame(&mut editor, &mut renderer);
    }
    assert_eq!(editor.ui.text(find(&editor, "box-make-status")), "A skin has no name");
    let coat = voxear_editor::box_model_window::MakeField::SkinPicture(0, "material0".into());
    editor.put_box_make(&coat, "Models/Blue Coat.png");
    for _ in 0..2 {
        frame(&mut editor, &mut renderer);
    }
    assert_eq!(editor.box_make().source().unwrap().settings.skins[0].name, "Blue Coat", "called as its picture is");
    let name = find(&editor, "box-make-skin-0");
    scroll_to(&mut editor, &mut renderer, name);
    type_in(&mut editor, &mut renderer, name, "Blue");
    shot(&mut renderer, "make_box_model_skins.png");

    // Hollow, and two eyes put on by hand, the second starting opposite the first.
    let walls = find(&editor, "box-make-walls");
    scroll_to(&mut editor, &mut renderer, walls);
    type_in(&mut editor, &mut renderer, walls, "2");
    for (field, value) in [("box-make-eye-0", "0.1"), ("box-make-eye-size-1", "0.02")] {
        let add = find(&editor, "box-make-add-eye");
        scroll_to(&mut editor, &mut renderer, add);
        click(&mut editor.ui, add);
        for _ in 0..2 {
            frame(&mut editor, &mut renderer);
        }
        let field = find(&editor, field);
        scroll_to(&mut editor, &mut renderer, field);
        type_in(&mut editor, &mut renderer, field, value);
        frame(&mut editor, &mut renderer);
    }
    shot(&mut renderer, "make_box_model_eyes.png");
    let settings = editor.box_make().source().unwrap().settings;
    let eye = |x: f32, size: f32| voxear_render::ModelEye { at: [x, 0.0, 0.0], size };
    assert_eq!((settings.walls, settings.eyes), (2, vec![eye(0.1, 0.05), eye(-0.1, 0.02)]));
    // A picture of its own says where it has gaps, and still does with another in its place.
    let own = voxear_editor::box_model_window::MakeField::Picture("material0".into());
    editor.put_box_make(&own, "Models/Grey Coat.png");
    for _ in 0..2 {
        frame(&mut editor, &mut renderer);
    }
    let gaps = find(&editor, "box-make-gaps-material0");
    scroll_to(&mut editor, &mut renderer, gaps);
    click(&mut editor.ui, gaps);
    for _ in 0..2 {
        frame(&mut editor, &mut renderer);
    }
    shot(&mut renderer, "make_box_model_gaps.png");
    editor.put_box_make(&own, "Models/Grey Coat.png");
    for _ in 0..2 {
        frame(&mut editor, &mut renderer);
    }
    assert!(editor.box_make().source().unwrap().pictures[0].gaps);

    // Coarser, its cubes whole on their bones, and its hat an item by a name of its own.
    let cubes = find(&editor, "box-make-cubes");
    scroll_to(&mut editor, &mut renderer, cubes);
    type_in(&mut editor, &mut renderer, cubes, "16");
    let stretch = find(&editor, "box-make-stretch");
    scroll_to(&mut editor, &mut renderer, stretch);
    click(&mut editor.ui, stretch);
    for _ in 0..2 {
        frame(&mut editor, &mut renderer);
    }
    assert!(editor.ui.find(editor.ui.root(), "box-make-overlap").is_some(), "what cubes that do not stretch have");
    assert!(editor.box_make().source().unwrap().settings.live_shapes.is_empty(), "whole cubes take no shapes later");
    let hat = find(&editor, "box-make-mesh-Hat");
    scroll_to(&mut editor, &mut renderer, hat);
    choose(&mut editor, &mut renderer, hat, 1);
    frame(&mut editor, &mut renderer);
    // A skin for the hat alone, which goes by the hat's new name after.
    let add = find(&editor, "box-make-add-skin");
    scroll_to(&mut editor, &mut renderer, add);
    click(&mut editor.ui, add);
    for _ in 0..2 {
        frame(&mut editor, &mut renderer);
    }
    let whose = find(&editor, "box-make-skin-for-1");
    scroll_to(&mut editor, &mut renderer, whose);
    choose(&mut editor, &mut renderer, whose, 1);
    let coat = voxear_editor::box_model_window::MakeField::SkinPicture(1, "material0".into());
    editor.put_box_make(&coat, "Models/Blue Coat.png");
    for _ in 0..2 {
        frame(&mut editor, &mut renderer);
    }
    shot(&mut renderer, "make_box_model_item_skin.png");
    let name = find(&editor, "box-make-item-Hat");
    scroll_to(&mut editor, &mut renderer, name);
    type_in(&mut editor, &mut renderer, name, "Top Hat");
    let settings = editor.box_make().source().unwrap().settings;
    let names = |skins: &[voxear_render::ModelSkin]| skins.iter().map(|skin| skin.name.clone()).collect::<Vec<_>>();
    assert_eq!(
        (names(&settings.skins), names(&settings.items[0].skins)),
        (vec!["Blue".into()], vec!["Blue Coat".into()])
    );
    shot(&mut renderer, "make_box_model_changed.png");
    let make = find(&editor, "box-make");
    scroll_to(&mut editor, &mut renderer, make);
    click(&mut editor.ui, make);
    frame(&mut editor, &mut renderer);
    assert!(editor.is_making_box_models());
    wait(&mut editor, &mut renderer, |editor| !editor.is_making_box_models());
    let read = |file: &str| read(&dir, file);
    let made = read("Models/Bar.boxmodel");
    assert_eq!(made.pixels_per_block.round(), 14.0, "16 up its metre and an eighth, half Tall");
    assert_eq!(made.clips.iter().map(|clip| clip.name.as_str()).collect::<Vec<_>>(), ["Kick", "Bar_Again"]);
    assert!(read("Models/Bar Top Hat.boxmodel").clips.is_empty());
    assert!(dir.join("Models/Bar Top Hat Blue Coat.png").exists() && !dir.join("Models/Bar Top Hat Blue.png").exists());
    let mut worn = made.clone();
    assert!(
        worn.wear(
            voxear_render::Sheet::from_picture(&std::fs::read(dir.join("Models/Bar Blue.png")).unwrap()).unwrap()
        )
    );
    assert!(worn.palette.iter().all(|[red, _, blue, _]| *red < 20 && *blue > 190), "{:?}", worn.palette);
    frame(&mut editor, &mut renderer);
    assert_eq!(editor.ui.text(find(&editor, "box-make")), "Make Again");

    // No body left is said, and nothing is made.
    let bar = find(&editor, "box-make-mesh-Bar");
    scroll_to(&mut editor, &mut renderer, bar);
    choose(&mut editor, &mut renderer, bar, 2);
    frame(&mut editor, &mut renderer);
    assert_eq!(editor.ui.text(find(&editor, "box-make-status")), "No mesh is Body");
    shot(&mut renderer, "make_box_model_none.png");
    // Opened on another model and back, it is as it was left.
    editor.open_box_make("Models/Bar_Again.gltf");
    frame(&mut editor, &mut renderer);
    assert_eq!(editor.ui.text(find(&editor, "box-make-path")), "Models/Bar_Again.boxmodel");
    editor.open_box_make("Models/Bar.gltf");
    wait(&mut editor, &mut renderer, |editor| editor.box_make().unread().is_empty());
    let source = editor.box_make().source().unwrap();
    assert_eq!((source.settings.cubes, source.settings.leave_out), (16, vec!["Bar".to_string()]));
    assert_eq!(source.settings.items[0].name, "Top Hat");
}
