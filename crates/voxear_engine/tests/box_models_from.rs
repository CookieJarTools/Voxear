//! Box models made from rigged, animated models: a skinned glTF made into a
//! `.boxmodel` of cubes that keeps its bones, its clip played by an Animator
//! as the source's would be (headless: no GPU, no scripts).

use voxear_core::math::Vec3;
use voxear_engine::{
    Content, Engine, Levels,
    box_models_from::{self, BoxModelSource},
};
use voxear_render::{BoneRole, BoxModel, Pose};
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
    // Made with the bar's shared skin left to one bone or the other, then with bones between them.
    let mut source = BoxModelSource { model: guid.to_string(), ..BoxModelSource::default() };
    source.settings.in_between = false;
    let made = box_models_from::make(&content, &source).unwrap();
    source.settings.in_between = true;
    let between = box_models_from::make(&content, &source).unwrap();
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
