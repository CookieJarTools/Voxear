//! Scripts and grass: a behaviour digs one kind of a terrain's grass up by
//! its mesh, and every kind, and a kind the terrain does not grow changes
//! nothing. Builds a copy of Hello with a field of two kinds added; skips
//! itself without .NET and the managed build.

use voxear_core::logging::LogCapture;
use voxear_engine::{Engine, Game, Project, scripts};
use voxear_terrain::file::TerrainFile;

/// A copy of Hello, inside the repository, where its scripts find the
/// engine to build against.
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
    dir
}

const WEEDER: &str = r#"using System.Numerics;
using Voxear;

namespace Hello;

public sealed class Weeder : Behaviour
{
	private int frame;

	protected override void Update()
	{
		if (++frame != 2)
		{
			return;
		}
		var middle = new Vector3(16f, 0f, 0f);
		Log.Info($"weeded {Terrain.ClearGrass(middle, 3f, MeshAsset.Sphere)}");
		Log.Info($"no such kind {Terrain.ClearGrass(middle, 3f, MeshAsset.Plane)}");
		Log.Info($"cleared {Terrain.ClearGrass(new Vector3(-16f, 0f, 0f), 3f)}");
	}
}
"#;

#[test]
fn a_script_digs_up_one_kind_of_grass_and_leaves_the_others() {
    if voxear_scripting::find_dotnet().is_none() || !voxear_engine::core_assembly("Debug").is_file() {
        return eprintln!("skipping: needs .NET and the managed build");
    }
    let log = LogCapture::default();
    let _logging = tracing::subscriber::set_default(voxear_core::logging::capturing_only(log.clone()));
    let dir = hello_copy();
    std::fs::write(dir.path().join("Scripts/Weeder.cs"), WEEDER).unwrap();
    // Grass of cubes and flowers of spheres everywhere on a flat field, grown as it loads.
    let mut file = TerrainFile { size: 128.0, resolution: 257, ..TerrainFile::default() };
    file.grass = ["builtin:cube", "builtin:sphere"]
        .into_iter()
        .map(|mesh| voxear_terrain::grass::Grass::new(Some(mesh.into())))
        .collect();
    std::fs::create_dir_all(dir.path().join("Terrains")).unwrap();
    std::fs::write(dir.path().join("Terrains/Field.terrain"), file.to_text()).unwrap();
    let objs = r#"
[[obj]]
id = 40
name = "Field"
position = [-64.0, 0.0, -64.0]
[obj.terrain]
data = "Terrains/Field.terrain"

[[obj]]
id = 43
name = "Weeder"
behaviours = ["Hello.Weeder"]
"#;
    let scene = dir.path().join("Scenes/Environment.scene");
    std::fs::write(&scene, std::fs::read_to_string(&scene).unwrap() + objs).unwrap();
    let project = Project::open(dir.path()).unwrap();
    scripts::build(&project).unwrap();
    let mut engine = Engine::new();
    engine.set_scripts(scripts::start(&project).unwrap().expect("Hello has scripts"));
    let mut game = Game::new(project, engine).unwrap();
    game.start(None).unwrap();
    for _ in 0..5 {
        game.tick(1.0 / 60.0, None);
    }
    let lines: Vec<String> = log.lock().unwrap().lines.iter().map(|line| line.message.clone()).collect();
    let said = |text: &str| lines.iter().any(|line| line == text);
    assert!(said("weeded True"), "{lines:?}");
    assert!(said("no such kind False"), "a kind the field does not grow changes nothing: {lines:?}");
    assert!(said("cleared True"), "{lines:?}");
    let world = &game.engine.world;
    let terrain = world.query_ref::<&voxear_terrain::Terrain>().into_iter().next().unwrap().clone();
    let grass = terrain.grass.as_ref().expect("its grass grown on load");
    // The field's corner is at (-64, 0, -64), a sample every half metre.
    let at =
        |x: f32, z: f32| (((x + 64.0) / file.spacing()).round() as i64, ((z + 64.0) / file.spacing()).round() as i64);
    let (weeded, cleared, untouched) = (at(16.0, 0.0), at(-16.0, 0.0), at(40.0, 40.0));
    let both = |(x, z): (i64, i64)| (grass.density_at(0, x, z), grass.density_at(1, x, z));
    assert_eq!(both(weeded), (255, 0), "the flowers dug up, the grass left");
    assert_eq!(both(cleared), (0, 0), "every kind dug up");
    assert_eq!(both(untouched), (255, 255));
}
