//! Box models made from rigged, animated models: a skinned glTF made into a
//! `.boxmodel` of cubes that keeps its bones, its clip played by an Animator
//! as the source's would be (headless: no GPU, no scripts).

use voxear_core::math::Vec3;
use voxear_engine::{
    Content, Engine, Levels,
    box_models_from::{self, BoxModelSource},
};
use voxear_render::{BoneRole, BoxModel, Pose, WornItem};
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

    source.settings.items = vec![WornItem { name: "Hat".into(), meshes: vec!["Hat".into()] }];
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
