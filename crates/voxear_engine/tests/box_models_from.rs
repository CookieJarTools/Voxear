//! Box models made from rigged, animated models: a skinned glTF made into a
//! `.boxmodel` of cubes that keeps its bones, its clip played by an Animator
//! as the source's would be (headless: no GPU, no scripts).

use voxear_core::math::Vec3;
use voxear_engine::{
    Content, Engine, Levels,
    box_models_from::{self, BoxModelSource},
};
use voxear_render::{
    BoneChange, BoneRole, BoxModel, MeshOnBone, ModelSkin, Pose, ShapeWorn, VoxelPrintPicture, WornItem, WornOn,
};
use voxear_scene::Name;

#[path = "support/skinned_bar.rs"]
mod skinned_bar;

const LEVEL: &str = "format = 1\n[[scene]]\nscene = \"Scenes/Field.scene\"\n";
/// An Obj drawing the box model, its Animator playing the source's Kick once.
const FIELD: &str = "format = 1\n[[obj]]\nid = 1\nname = \"Bar\"\n[obj.model]\nmodel = \"Models/Bar.boxmodel\"\n[obj.animator]\nclip = \"Kick\"\nlooping = false\n";

fn project() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let (gltf, bin) = skinned_bar::bar();
    for (path, bytes) in [
        ("Levels/Field.level", LEVEL.as_bytes().to_vec()),
        ("Scenes/Field.scene", FIELD.as_bytes().to_vec()),
        ("Models/Bar.gltf", gltf.into_bytes()),
        ("Models/Bar.bin", bin),
    ] {
        let path = dir.path().join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, bytes).unwrap();
    }
    dir
}

#[test]
fn a_skinned_model_becomes_cubes_on_its_bones_and_an_animator_plays_its_clip() {
    let dir = project();
    let mut content = Content::open(dir.path()).unwrap();
    let guid = content.db().guid_of("Models/Bar.gltf").expect("the glTF is in the project");
    // Its cubes whole on their bones, the bar's shared skin left to one or the other, then to bones between them.
    let mut source = BoxModelSource { model: guid.to_string(), ..BoxModelSource::default() };
    (source.settings.stretch, source.settings.in_between) = (false, false);
    let made = box_models_from::make(&content, &source).unwrap().model;
    source.settings.in_between = true;
    let between = box_models_from::make(&content, &source).unwrap().model;
    let names: Vec<&str> = between.bones[2..].iter().map(|bone| bone.name.as_str()).collect();
    assert!(!names.is_empty(), "the skin both move goes to bones between them");
    assert!(names.iter().all(|name| name.starts_with("Body to Leg") || name.starts_with("Leg to Body")), "{names:?}");
    assert!(between.bones[2..].iter().all(|bone| bone.parent.is_some_and(|parent| parent < 2)));
    let kicked = &between.clips[0];
    assert!(kicked.tracks.iter().any(|track| track.bone.starts_with("Body to Leg")), "turned part of the way");

    // 32 cubes across its metre; each bone's cubes one sculpted box. The leg's is the lower half and a cube over:
    // as the Kick moves it, each cube goes with the bone that keeps it nearer where the skin goes.
    assert_eq!(made.pixels_per_block.round(), 32.0);
    let (body, leg) = (made.find_bone("Body").unwrap(), made.find_bone("Leg").unwrap());
    assert_eq!(made.bones[leg].parent, Some(body));
    assert_eq!(made.bones[body].pivot.y.round(), 16.0, "half a metre up");
    assert_eq!(made.bones[leg].pivot, Vec3::ZERO, "at its parent's pivot");
    let [legs, upper] = [leg, body].map(|bone| made.bones[bone].boxes[0].clone());
    let voxels = legs.voxels.as_ref().expect("sculpted from cubes");
    assert_eq!(legs.size[1], 17, "half the bar tall, and the overlap: {:?}", legs.size);
    assert!(voxels.solid() > 6 * 6 * 16, "solid all through: {}", voxels.solid());
    assert!(legs.from.y <= -15.5 && legs.from.y >= -17.0, "from the foot up to its pivot: {}", legs.from.y);
    assert!(upper.from.y >= -2.0 && upper.from.y <= 0.0, "the body's from its pivot up: {}", upper.from.y);
    assert_eq!((made.bones[leg].role, made.bones[body].role), (BoneRole::Leg, BoneRole::Body), "named so");

    // The clip comes too, keyed on the leg alone: a quarter turn forward about X at its end.
    assert_eq!(made.clips.len(), 1);
    let kick = &made.clips[0];
    assert_eq!((kick.name.as_str(), kick.looping), ("Kick", false));
    assert!((kick.length - 1.0).abs() < 1e-4);
    assert_eq!(kick.tracks.iter().map(|track| track.bone.as_str()).collect::<Vec<_>>(), ["Leg"]);
    let last = kick.tracks[0].keys.last().unwrap();
    assert!((last.rotation - Vec3::new(-90.0, 0.0, 0.0)).length() < 0.1, "{:?}", last.rotation);
    assert!(kick.tracks[0].keys.len() <= 21, "keys a line gives left out: {}", kick.tracks[0].keys.len());

    // Written and read back as a model, an Animator plays its Kick: the leg's foot swings forward.
    box_models_from::write(&mut content, "Models/Bar.boxmodel", &made).unwrap();
    let text = std::fs::read_to_string(dir.path().join("Models/Bar.boxmodel")).unwrap();
    assert_eq!(BoxModel::parse(&text).unwrap().clips[0].tracks.len(), 1);
    let mut content = Content::open(dir.path()).unwrap();
    let (mut engine, mut levels) = (Engine::new(), Levels::default());
    levels.load(&mut engine, &mut content, None, "Levels/Field.level").unwrap();
    let bar = engine.world.query_ref::<(voxear_ecs::Entity, &Name)>().into_iter().find(|(_, name)| name.0 == "Bar");
    let bar = bar.expect("the scene's Bar").0;
    for _ in 0..75 {
        voxear_engine::animation::give_clips(&mut engine.world, &mut content);
        engine.tick(1.0 / 60.0);
    }
    let pose = engine.world.get::<Pose>(bar).expect("posed by its Animator");
    let foot = pose.bones[leg].transform_point3(Vec3::new(0.0, -0.5, 0.0));
    assert!((foot - Vec3::new(0.0, 0.5, 0.5)).length() < 0.02, "kicked forward to hip height: {foot}");
}

#[test]
fn a_file_of_the_move_the_model_holds_unnamed_names_it_and_one_of_its_other_colours_brings_nothing() {
    let (gltf, mut bin) = skinned_bar::bar();
    let unnamed = gltf.replace("\"Kick\"", "\"Take 001\"");
    // The clips made of the bar's file with another beside it, both moving as `bin` has it.
    let clips = |model: &str, beside: &str, bin: &[u8]| -> Vec<String> {
        let dir = project();
        let models = dir.path().join("Models");
        std::fs::write(models.join("Bar.gltf"), model).unwrap();
        std::fs::write(models.join(format!("{beside}.gltf")), &unnamed).unwrap();
        std::fs::write(models.join("Bar.bin"), bin).unwrap();
        let content = Content::open(dir.path()).unwrap();
        let guid = |path: &str| content.db().guid_of(path).unwrap().to_string();
        let files = box_models_from::clip_files_beside(&content, "Models/Bar.gltf");
        assert_eq!(files, [format!("Models/{beside}.gltf")]);
        let source = BoxModelSource {
            model: guid("Models/Bar.gltf"),
            clips: files.iter().map(|file| guid(file)).collect(),
            ..BoxModelSource::default()
        };
        let made = box_models_from::make(&content, &source).unwrap().model;
        made.clips.into_iter().map(|clip| clip.name).collect()
    };
    assert_eq!(clips(&unnamed, "Bar_Kick", &bin), ["Bar_Kick"], "named by the file");
    assert_eq!(clips(&gltf, "Bar_Black", &bin), ["Kick"], "named already");
    // Its last key turned as its first: the pose the bar was bound in.
    bin.copy_within(344..360, 360);
    assert_eq!(clips(&unnamed, "Bar_Black", &bin), ["Take 001"], "only a pose");
}

#[test]
fn a_mesh_of_its_own_is_left_out_or_made_an_item_worn_on_the_same_bones() {
    // The bar with a flat hat: the bar's mesh again, squashed, no skin moving it, at the foot the Leg moves.
    let dir = project();
    let (gltf, _) = skinned_bar::bar();
    let hatted = gltf
        .replace(
            "{ \"name\": \"Leg\" }",
            "{ \"name\": \"Leg\" }, { \"name\": \"Hat\", \"mesh\": 0, \"scale\": [1.5, 0.1, 1.5] }",
        )
        .replace("\"nodes\": [0, 1] }]", "\"nodes\": [0, 1, 3] }]");
    assert!(hatted.contains("[0, 1, 3]"));
    std::fs::write(dir.path().join("Models/Bar.gltf"), hatted).unwrap();
    let mut content = Content::open(dir.path()).unwrap();
    let guid = content.db().guid_of("Models/Bar.gltf").unwrap();
    let mut source = BoxModelSource { model: guid.to_string(), ..BoxModelSource::default() };
    let cubes = |model: &BoxModel| -> u32 {
        model.boxes().filter_map(|(_, _, model_box)| model_box.voxels.as_ref()).map(|cubes| cubes.solid() as u32).sum()
    };
    let both = box_models_from::make(&content, &source).unwrap();
    assert!(both.items.is_empty());
    let wrong = |settings: &voxear_render::BoxModelFromModel| {
        let source = BoxModelSource { settings: settings.clone(), ..source.clone() };
        format!("{:#}", box_models_from::make(&content, &source).err().expect("refused"))
    };
    let mut settings = source.settings.clone();
    settings.leave_out = vec!["Boots".into()];
    assert!(wrong(&settings).ends_with("no mesh called Boots: its meshes are Bar, Hat"), "{}", wrong(&settings));
    settings.leave_out = vec!["Hat".into()];
    let without = box_models_from::make(&content, &BoxModelSource { settings, ..source.clone() }).unwrap();
    assert!(cubes(&without.model) < cubes(&both.model));

    source.settings.items = vec![WornItem { name: "Hat".into(), meshes: vec!["Hat".into()], ..WornItem::default() }];
    let made = box_models_from::make(&content, &source).unwrap();
    assert_eq!(cubes(&made.model), cubes(&without.model), "the bar as it is without it");
    let (name, hat) = &made.items[0];
    let bones = |model: &BoxModel| -> Vec<String> { model.bones.iter().map(|bone| bone.name.clone()).collect() };
    assert_eq!((name.as_str(), bones(hat)), ("Hat", bones(&made.model)));
    assert_eq!((hat.pixels_per_block, hat.clips.len()), (made.model.pixels_per_block, 0));
    let leg = hat.find_bone("Leg").unwrap();
    assert!(!hat.bones[leg].boxes.is_empty() && hat.bones[1 - leg].boxes.is_empty(), "all of it on the Leg");
    let written = box_models_from::write_made(&mut content, "Models/Bar.boxmodel", &made).unwrap();
    assert_eq!(written, ["Models/Bar Hat.boxmodel"]);

    // Its bones stand where the bar's do, so an Obj that follows the bar's puts it where it was.
    let text = std::fs::read_to_string(dir.path().join(&written[0])).unwrap();
    let worn = BoxModel::parse(&text).unwrap();
    for (own, body) in worn.rest_matrices().iter().zip(made.model.rest_matrices()) {
        assert!(own.abs_diff_eq(body, 1e-4));
    }
}

#[test]
fn an_item_from_another_file_goes_on_the_bones_of_its_names_or_on_one_bone() {
    // The bar's own file again is a sleeve on the same bones; without its skin it is a thing at its own origin.
    let dir = project();
    let (gltf, _) = skinned_bar::bar();
    std::fs::write(dir.path().join("Models/Sleeve.gltf"), &gltf).unwrap();
    let still = gltf.replace("\"mesh\": 0, \"skin\": 0", "\"mesh\": 0, \"scale\": [0.5, 0.5, 0.5]");
    assert_ne!(still, gltf);
    std::fs::write(dir.path().join("Models/Horn.gltf"), &still).unwrap();
    let content = Content::open(dir.path()).unwrap();
    let guid = |path: &str| content.db().guid_of(path).unwrap().to_string();
    let mut source = BoxModelSource { model: guid("Models/Bar.gltf"), ..BoxModelSource::default() };
    let sleeve = WornItem { name: "Sleeve".into(), file: Some(guid("Models/Sleeve.gltf")), ..WornItem::default() };
    let on = WornOn { bone: "Body".into(), position: [0.0, 0.5, 0.0], ..WornOn::default() };
    let horn =
        WornItem { name: "Horn".into(), file: Some(guid("Models/Horn.gltf")), on: Some(on), ..WornItem::default() };
    let alone = box_models_from::make(&content, &source).unwrap().model;
    source.settings.items = vec![sleeve.clone(), horn.clone()];
    let made = box_models_from::make(&content, &source).unwrap();
    assert_eq!(made.model.boxes().count(), alone.boxes().count(), "the bar as it was");
    let height = |model: &BoxModel| {
        let mesh = model.mesh_posed(&model.rest_matrices());
        let heights = mesh.vertices.iter().map(|vertex| vertex.position[1]);
        (heights.clone().fold(f32::MAX, f32::min), heights.fold(f32::MIN, f32::max))
    };
    let [(_, sleeve_made), (_, horn_made)] = &made.items[..] else { panic!("two items") };
    let near = |a: f32, b: f32| (a - b).abs() < 0.05;
    let (low, high) = height(sleeve_made);
    assert!(near(low, 0.0) && near(high, 1.0), "over the bar: {low} to {high}");
    assert!(sleeve_made.bones.iter().filter(|bone| !bone.boxes.is_empty()).count() > 1, "bends as the bar does");
    // Body is half way up, and the horn half a metre above that and half a metre long.
    let (low, high) = height(horn_made);
    assert!(near(low, 1.0) && near(high, 1.5), "on top of the bar: {low} to {high}");
    let worn: Vec<&str> =
        horn_made.bones.iter().filter(|bone| !bone.boxes.is_empty()).map(|bone| bone.name.as_str()).collect();
    assert_eq!(worn, ["Body"], "whole with its bone");
    let refused = |item: WornItem| {
        let mut source = source.clone();
        source.settings.items = vec![sleeve.clone(), item];
        format!("{:#}", box_models_from::make(&content, &source).err().expect("refused"))
    };
    let nowhere = WornOn { bone: "Tail".into(), ..WornOn::default() };
    assert!(refused(WornItem { on: Some(nowhere), ..horn.clone() }).ends_with("no bone called Tail"));
    assert!(refused(WornItem { name: "Sleeve".into(), ..horn }).ends_with("two items are called Sleeve"));
    let has = box_models_from::contents_of(&content, "Models/Bar.gltf").unwrap();
    let bones: Vec<_> = has.bones.iter().map(|bone| (bone.name.as_str(), bone.parent, bone.role)).collect();
    assert_eq!(bones, [("Body", None, BoneRole::Body), ("Leg", Some(0), BoneRole::Leg)]);
    assert_eq!(has.clips, 1);
    assert_eq!(has.meshes.iter().map(|mesh| (mesh.name.as_str(), mesh.hidden)).collect::<Vec<_>>(), [("Bar", false)]);
}

#[test]
fn an_item_bound_apart_from_its_skeleton_goes_on_the_models_bones() {
    // The bar's own file again, its mesh bound half a metre along Z of its bones, under a bone that moves none of it.
    let dir = project();
    let (gltf, mut bin) = skinned_bar::bar();
    let mut move_z = |at: usize, by: f32| {
        let z = f32::from_le_bytes(bin[at..at + 4].try_into().unwrap()) + by;
        bin[at..at + 4].copy_from_slice(&z.to_le_bytes());
    };
    (0..12).for_each(|point| move_z(point * 12 + 8, 0.5));
    (0..2).for_each(|bind| move_z(376 + bind * 64 + 56, -0.5));
    let apart = gltf
        .replace("Bar.bin", "Sleeve.bin")
        .replace("{ \"name\": \"Leg\" }", "{ \"name\": \"Leg\" },\n    { \"name\": \"Top\", \"children\": [1] }")
        .replace("\"nodes\": [0, 1]", "\"nodes\": [0, 3]")
        .replace("\"node\": 2, \"path\": \"rotation\"", "\"node\": 3, \"path\": \"rotation\"");
    std::fs::write(dir.path().join("Models/Sleeve.gltf"), apart).unwrap();
    std::fs::write(dir.path().join("Models/Sleeve.bin"), bin).unwrap();
    let content = Content::open(dir.path()).unwrap();
    let guid = |path: &str| content.db().guid_of(path).unwrap().to_string();
    let mut source = BoxModelSource { model: guid("Models/Bar.gltf"), ..BoxModelSource::default() };
    source.settings.items =
        vec![WornItem { name: "Sleeve".into(), file: Some(guid("Models/Sleeve.gltf")), ..WornItem::default() }];
    let made = box_models_from::make(&content, &source).unwrap();
    let middle = |model: &BoxModel| {
        let mesh = model.mesh_posed(&model.rest_matrices());
        mesh.vertices.iter().map(|vertex| Vec3::from(vertex.position)).sum::<Vec3>() / mesh.vertices.len() as f32
    };
    let (bar, sleeve) = (middle(&made.model), middle(&made.items[0].1));
    assert!(bar.abs_diff_eq(sleeve, 0.02), "the sleeve at {sleeve}, the bar at {bar}");
}

#[test]
fn cubes_that_stretch_keep_the_weights_of_the_skin_and_come_back_from_the_file() {
    let dir = project();
    let mut content = Content::open(dir.path()).unwrap();
    let guid = content.db().guid_of("Models/Bar.gltf").unwrap();
    let made =
        box_models_from::make(&content, &BoxModelSource { model: guid.to_string(), ..Default::default() }).unwrap();
    assert_eq!(made.model.bones.len(), 2, "no bones made between them");
    let bends = |model: &BoxModel| -> Vec<_> {
        let boxes =
            model.boxes().map(|(_, _, model_box)| (model_box.size, model_box.voxels.clone().expect("sculpted")));
        let cells = boxes.flat_map(|(size, cubes)| {
            let each = (0..size.iter().product())
                .map(move |at: u32| [at % size[0], at / size[0] % size[1], at / (size[0] * size[1])]);
            each.map(move |cell| cubes.bend(cell)).collect::<Vec<_>>()
        });
        cells.collect()
    };
    let shared = bends(&made.model).iter().flatten().filter(|bend| bend.parts[1] > 0).count();
    assert!(shared > 0, "cubes the Body and the Leg both move");
    box_models_from::write_made(&mut content, "Models/Bar.boxmodel", &made).unwrap();
    let text = std::fs::read_to_string(dir.path().join("Models/Bar.boxmodel")).unwrap();
    assert_eq!(bends(&BoxModel::parse(&text).unwrap()), bends(&made.model));
}

#[test]
fn bones_are_merged_renamed_and_moved_the_clips_moving_the_skin_as_before_and_the_model_knows_what_made_it() {
    let dir = project();
    let mut content = Content::open(dir.path()).unwrap();
    let guid = content.db().guid_of("Models/Bar.gltf").unwrap();
    let mut source = BoxModelSource { model: guid.to_string(), ..BoxModelSource::default() };
    let usual = box_models_from::make(&content, &source).unwrap().model;
    let leg = |name: &str, moved| BoneChange {
        bone: "Leg".into(),
        name: Some(name.into()),
        role: Some(BoneRole::Tail),
        moved,
        ..BoneChange::default()
    };
    // Where the lowest skin is at the end of the Kick.
    let ends = |model: &BoxModel| {
        let clip = &model.clips[0];
        let bones = model.clip_matrices(clip, clip.length);
        let mesh = model.mesh_posed(&bones);
        let all = mesh.vertices.iter().map(|vertex| Vec3::from(vertex.position));
        all.fold((Vec3::MAX, Vec3::MIN), |(low, high), at| (low.min(at), high.max(at)))
    };
    source.settings.bones = vec![leg("Shin", [0.0, 0.25, 0.0])];
    let made = box_models_from::make(&content, &source).unwrap().model;
    let shin = made.find_bone("Shin").expect("renamed");
    assert!(made.find_bone("Leg").is_none());
    assert_eq!(made.bones[shin].role, BoneRole::Tail);
    assert!((made.bones[shin].pivot.y - 8.0).abs() < 0.1, "a quarter of a metre up: {}", made.bones[shin].pivot);
    assert_eq!(made.clips[0].tracks[0].bone, "Shin");
    let ((low, high), (was_low, was_high)) = (ends(&made), ends(&usual));
    assert!((low - was_low).length() < 0.01 && (high - was_high).length() < 0.01, "{low} {high}, {was_low} {was_high}");

    // Merged into the body, nothing is left for the clip to move.
    source.settings.bones = vec![BoneChange { bone: "Leg".into(), into: Some("Body".into()), ..BoneChange::default() }];
    let merged = box_models_from::make(&content, &source).unwrap();
    assert_eq!(merged.model.bones.iter().map(|bone| bone.name.as_str()).collect::<Vec<_>>(), ["Body"]);
    assert!(merged.model.clips.iter().all(|clip| clip.tracks.iter().all(|track| track.bone == "Body")));

    // The file says what made it, and whether it was changed by hand since.
    box_models_from::write_made(&mut content, "Models/Bar.boxmodel", &merged).unwrap();
    let kept = box_models_from::made_from(&content, "Models/Bar.boxmodel").expect("kept with it");
    assert_eq!((kept.changed, &kept.source), (false, &source));
    let changed = || box_models_from::changed_by_hand(&content, "Models/Bar.boxmodel", &source);
    assert!(changed().is_empty());
    let mut model = merged.model.clone();
    model.changed_by_hand();
    std::fs::write(dir.path().join("Models/Bar.boxmodel"), model.to_text()).unwrap();
    assert_eq!(changed(), ["Models/Bar.boxmodel"]);
    assert_eq!(box_models_from::item_path("Models/Bar.boxmodel", "Hat"), "Models/Bar Hat.boxmodel");
    assert_eq!(box_models_from::body_path("Models/Bar Hat.boxmodel", "Hat").as_deref(), Some("Models/Bar.boxmodel"));

    // A mesh put whole on one bone goes only with that bone.
    source.settings.bones = Vec::new();
    source.settings.on_bones = vec![MeshOnBone { mesh: "Bar".into(), bone: "Body".into() }];
    let whole = box_models_from::make(&content, &source).unwrap().model;
    let (low, high) = ends(&whole);
    assert!((high.y - low.y - 1.0).abs() < 0.05, "standing straight through its kick: {low} {high}");
}

#[test]
fn a_models_shapes_are_made_in_its_cubes_or_kept_for_an_obj_to_wear() {
    // The bar with two shapes of its top ring: Tall, a quarter of a metre up, and Fat, a fifth of one out to a side.
    let dir = project();
    let (shaped, bin) = skinned_bar::shaped_bar();
    std::fs::write(dir.path().join("Models/Bar.gltf"), shaped).unwrap();
    std::fs::write(dir.path().join("Models/Bar.bin"), bin).unwrap();
    let mut content = Content::open(dir.path()).unwrap();
    assert_eq!(box_models_from::contents_of(&content, "Models/Bar.gltf").unwrap().shapes, ["Tall", "Fat"]);
    let guid = content.db().guid_of("Models/Bar.gltf").unwrap();
    let mut source = BoxModelSource { model: guid.to_string(), ..BoxModelSource::default() };
    source.settings.measure = voxear_render::CubeMeasure::PerMetre;
    let top = |model: &BoxModel| {
        model.mesh().vertices.iter().map(|vertex| vertex.position[1]).fold(f32::NEG_INFINITY, f32::max)
    };
    let plain = box_models_from::make(&content, &source).unwrap().model;
    assert!(plain.shapes.is_empty() && plain.mesh().shapes.is_empty(), "none unless asked for");

    // Made in Tall, its cubes stand as high as the skin does then.
    source.settings.shapes = vec![ShapeWorn { name: "Tall".into(), weight: 1.0 }];
    let tall = box_models_from::make(&content, &source).unwrap().model;
    assert!((top(&tall) - top(&plain) - 0.25).abs() < 0.04, "{} from {}", top(&tall), top(&plain));

    // Kept live, the cubes at the top move by all of it, those half way up by none, and those between by some; a glTF's
    // X comes in the other way about.
    source.settings.shapes.clear();
    source.settings.live_shapes = vec!["Tall".into(), "Fat".into()];
    let live = box_models_from::make(&content, &source).unwrap().model;
    assert_eq!(live.shapes, ["Tall", "Fat"]);
    let mesh = live.mesh();
    for (vertex, [tall, fat]) in
        mesh.vertices.iter().zip(mesh.shapes[0].positions.iter().zip(&mesh.shapes[1].positions).map(|(a, b)| [a, b]))
    {
        let up = ((vertex.position[1] - 0.5) * 2.0).clamp(0.0, 1.0);
        assert!((tall[1] - 0.25 * up).abs() < 0.03, "at {:?}: {tall:?}", vertex.position);
        assert!((fat[0] + 0.2 * up).abs() < 0.03 && fat[1].abs() < 1e-3, "at {:?}: {fat:?}", vertex.position);
    }
    box_models_from::write(&mut content, "Models/Bar.boxmodel", &live).unwrap();
    let text = std::fs::read_to_string(dir.path().join("Models/Bar.boxmodel")).unwrap();
    assert_eq!(BoxModel::parse(&text).unwrap(), live);

    let refused = |source: &BoxModelSource| format!("{:#}", box_models_from::make(&content, source).err().unwrap());
    source.settings.stretch = false;
    assert!(refused(&source).contains("only cubes that stretch"), "{}", refused(&source));
    source.settings.live_shapes = vec!["Thin".into()];
    assert!(refused(&source).ends_with("no shape called Thin: its shapes are Tall, Fat"), "{}", refused(&source));
}

#[test]
fn a_models_other_skins_are_pictures_that_colour_its_cubes_and_write_over_no_other() {
    let dir = project();
    let (gltf, bin) = skinned_bar::bar();
    std::fs::write(dir.path().join("Models/Bar.gltf"), skinned_bar::painted(&gltf)).unwrap();
    std::fs::write(dir.path().join("Models/Bar.bin"), bin).unwrap();
    let paint = |file: &str, color: [u8; 4]| {
        std::fs::write(dir.path().join(file), voxear_render::Sheet::filled(4, 4, color).to_png().unwrap()).unwrap();
    };
    paint("Red.png", [200, 10, 10, 255]);
    paint("Blue.png", [10, 10, 200, 255]);
    let mut content = Content::open(dir.path()).unwrap();
    let guid = |content: &Content, path: &str| content.db().guid_of(path).unwrap().to_string();
    let part = box_models_from::contents_of(&content, "Models/Bar.gltf").unwrap().materials[0].0.clone();
    let picture =
        |path: &str| vec![VoxelPrintPicture { part: part.clone(), picture: guid(&content, path), gaps: false }];
    let mut source = BoxModelSource {
        model: guid(&content, "Models/Bar.gltf"),
        pictures: picture("Red.png"),
        ..BoxModelSource::default()
    };
    let plain = box_models_from::make(&content, &source).unwrap();
    source.settings.skins = vec![ModelSkin { name: "Blue".into(), pictures: picture("Blue.png") }];
    let made = box_models_from::make(&content, &source).unwrap();
    assert_eq!(
        (&made.model.palette, &made.model.bones),
        (&plain.model.palette, &plain.model.bones),
        "itself as before"
    );
    let [skin] = &made.skins[..] else { panic!("{} skins", made.skins.len()) };
    let mut worn = made.model.clone();
    assert!(worn.wear(skin.sheet.clone()));
    let near = |[r, g, b, _]: [u8; 4], to: [u8; 3]| [r, g, b].iter().zip(to).all(|(a, b)| a.abs_diff(b) < 4);
    assert!(made.model.palette.iter().all(|color| near(*color, [200, 10, 10])), "{:?}", made.model.palette);
    assert!(worn.palette.iter().all(|color| near(*color, [10, 10, 200])), "{:?}", worn.palette);

    // A picture of that name that is not its own is left, and nothing is written; its own is written again.
    paint("Models/Bar Blue.png", [1, 2, 3, 255]);
    let refused = box_models_from::write_made(&mut content, "Models/Bar.boxmodel", &made).err().unwrap();
    assert!(format!("{refused:#}").contains("Bar Blue.png is there already"), "{refused:#}");
    assert!(!dir.path().join("Models/Bar.boxmodel").exists());
    std::fs::remove_file(dir.path().join("Models/Bar Blue.png")).unwrap();
    for _ in 0..2 {
        box_models_from::write_made(&mut content, "Models/Bar.boxmodel", &made).unwrap();
    }
    let kept = std::fs::read(dir.path().join("Models/Bar Blue.png")).unwrap();
    assert_eq!(voxear_render::Sheet::from_picture(&kept).unwrap(), skin.sheet);
    let import = voxear_assets::TextureImport::read(&dir.path().join("Models/Bar Blue.png"));
    assert!(!import.compress, "a build ships its pixels as they are");
}

#[test]
fn a_model_is_made_hollow_with_the_eyes_and_the_gaps_it_is_given() {
    let dir = project();
    let (gltf, bin) = skinned_bar::bar();
    std::fs::write(dir.path().join("Models/Bar.gltf"), skinned_bar::painted(&gltf)).unwrap();
    std::fs::write(dir.path().join("Models/Bar.bin"), bin).unwrap();
    for (file, color) in [("Clear.png", [200, 10, 10, 0]), ("Red.png", [200, 10, 10, 255])] {
        std::fs::write(dir.path().join(file), voxear_render::Sheet::filled(4, 4, color).to_png().unwrap()).unwrap();
    }
    let mut content = Content::open(dir.path()).unwrap();
    let guid = |path: &str| content.db().guid_of(path).unwrap().to_string();
    let part = box_models_from::contents_of(&content, "Models/Bar.gltf").unwrap().materials[0].0.clone();
    let picture = |path: &str, gaps: bool| VoxelPrintPicture { part: part.clone(), picture: guid(path), gaps };
    let (whole, cut, red) = (picture("Clear.png", false), picture("Clear.png", true), picture("Red.png", false));
    let mut source =
        BoxModelSource { model: guid("Models/Bar.gltf"), pictures: vec![whole.clone()], ..BoxModelSource::default() };
    let cubes = |model: &BoxModel| -> usize {
        model.boxes().filter_map(|(_, _, sculpted)| sculpted.voxels.as_ref()).map(|voxels| voxels.solid()).sum()
    };
    let solid = box_models_from::make(&content, &source).unwrap();
    assert!(solid.eyes.is_empty(), "a bar has none: {:?}", solid.eyes);

    // One cube thick, it has the same outside and fewer cubes; its eyes are those given, kept in its file.
    source.settings.walls = 1;
    source.settings.eyes = vec![voxear_render::ModelEye { at: [0.1, 0.9, 0.2], size: 0.05 }];
    let hollow = box_models_from::make(&content, &source).unwrap();
    assert!(cubes(&hollow.model) < cubes(&solid.model), "{} of {}", cubes(&hollow.model), cubes(&solid.model));
    assert_eq!(hollow.eyes, source.settings.eyes);
    box_models_from::write_made(&mut content, "Models/Bar.boxmodel", &hollow).unwrap();
    let from = box_models_from::made_from(&content, "Models/Bar.boxmodel").unwrap();
    assert_eq!((from.source.settings.walls, &from.source.settings.eyes), (1, &source.settings.eyes));
    assert!(from.found_eyes.is_empty(), "given, not found");

    // All see-through, it is whole as a picture is, and nothing where its picture has gaps; so in a skin of that part.
    source.pictures = vec![cut.clone()];
    let refused = |source: &BoxModelSource| format!("{:#}", box_models_from::make(&content, source).err().unwrap());
    assert!(refused(&source).contains("may be all gaps"), "{}", refused(&source));
    source.pictures = vec![red];
    source.settings.skins = vec![ModelSkin { name: "Clear".into(), pictures: vec![whole] }];
    assert!(box_models_from::make(&content, &source).is_ok());
    source.settings.skins[0].pictures = vec![cut];
    assert!(refused(&source).contains("may be all gaps"), "{}", refused(&source));
}

#[test]
fn an_item_comes_in_the_models_skins_or_in_its_own_alone() {
    // The bar with a flat hat in the same paint, and the bar's file again as a sleeve.
    let dir = project();
    let (gltf, bin) = skinned_bar::bar();
    let gltf = skinned_bar::painted(&gltf);
    let hatted = gltf
        .replace(
            "{ \"name\": \"Leg\" }",
            "{ \"name\": \"Leg\" }, { \"name\": \"Hat\", \"mesh\": 0, \"scale\": [1.5, 0.1, 1.5] }",
        )
        .replace("\"nodes\": [0, 1] }]", "\"nodes\": [0, 1, 3] }]");
    std::fs::write(dir.path().join("Models/Bar.gltf"), hatted).unwrap();
    std::fs::write(dir.path().join("Models/Sleeve.gltf"), gltf).unwrap();
    std::fs::write(dir.path().join("Models/Bar.bin"), bin).unwrap();
    for (file, color) in
        [("Red.png", [200, 10, 10, 255]), ("Blue.png", [10, 10, 200, 255]), ("Gold.png", [200, 160, 10, 255])]
    {
        std::fs::write(dir.path().join(file), voxear_render::Sheet::filled(4, 4, color).to_png().unwrap()).unwrap();
    }
    let mut content = Content::open(dir.path()).unwrap();
    let guid = |path: &str| content.db().guid_of(path).unwrap().to_string();
    let part = box_models_from::contents_of(&content, "Models/Bar.gltf").unwrap().materials[0].0.clone();
    let picture = |path: &str| vec![VoxelPrintPicture { part: part.clone(), picture: guid(path), gaps: false }];
    let skin = |name: &str, path: &str| ModelSkin { name: name.into(), pictures: picture(path) };
    let hat = WornItem { name: "Hat".into(), meshes: vec!["Hat".into()], ..WornItem::default() };
    let sleeve = WornItem {
        name: "Sleeve".into(),
        file: Some(guid("Models/Sleeve.gltf")),
        pictures: picture("Red.png"),
        skins: vec![skin("Gold", "Gold.png")],
        ..WornItem::default()
    };
    let mut source =
        BoxModelSource { model: guid("Models/Bar.gltf"), pictures: picture("Red.png"), ..BoxModelSource::default() };
    source.settings.skins = vec![skin("Blue", "Blue.png")];
    source.settings.items = vec![hat, sleeve];
    let named = |made: &voxear_render::BoxModelMade| -> Vec<(Option<String>, String)> {
        let mut named: Vec<_> = made.skins.iter().map(|skin| (skin.item.clone(), skin.name.clone())).collect();
        named.sort();
        named
    };
    let of = |item: Option<&str>, name: &str| (item.map(String::from), name.to_string());
    let made = box_models_from::make(&content, &source).unwrap();
    assert_eq!(named(&made), [of(None, "Blue"), of(Some("Hat"), "Blue"), of(Some("Sleeve"), "Gold")]);
    let gold = made.skins.iter().find(|skin| skin.name == "Gold").unwrap();
    let mut worn = made.items[1].1.clone();
    assert!(worn.wear(gold.sheet.clone()));
    assert!(worn.palette.iter().all(|[r, g, b, _]| *r > 190 && *g > 150 && *b < 20), "{:?}", worn.palette);

    // A mesh of the model's too, and two skins of a name are refused by the item's.
    source.settings.items[0].skins = vec![skin("Gold", "Gold.png")];
    let made = box_models_from::make(&content, &source).unwrap();
    assert_eq!(named(&made), [of(None, "Blue"), of(Some("Hat"), "Gold"), of(Some("Sleeve"), "Gold")]);
    let mut twice = source.clone();
    twice.settings.items[0].skins.push(skin("Gold", "Blue.png"));
    let refused = format!("{:#}", box_models_from::make(&content, &twice).err().unwrap());
    assert_eq!(refused, "making a box model of Models/Bar.gltf: making Hat: two skins are called Gold");

    // Each is beside its item, written over when made again.
    for _ in 0..2 {
        box_models_from::write_made(&mut content, "Models/Bar.boxmodel", &made).unwrap();
    }
    for file in ["Bar Blue.png", "Bar Hat Gold.png", "Bar Sleeve Gold.png"] {
        assert!(dir.path().join("Models").join(file).exists(), "{file}");
    }
    let kept = box_models_from::made_from(&content, "Models/Bar.boxmodel").unwrap();
    assert_eq!(kept.source, source, "and it knows them");
}
