//! Scripts stamp the ground: a hill and the top of a mesh, laid by
//! `Terrain.Stamp`, kept as bytes and put back from them, the mesh's top
//! found again by its key. A test file of its own, as .NET starts once a
//! process; skips itself without .NET and the managed build.

use voxear_core::logging::LogCapture;
use voxear_engine::{Engine, Game, Project, scripts};
use voxear_terrain::{Heightmap, file::TerrainFile};

/// A field 128 m across, its corner at (-64, 2, -64), rising 0.1 m a metre
/// along x, and an Obj for the stamper.
const OBJS: &str = r#"
[[obj]]
id = 40
name = "Field"
position = [-64.0, 2.0, -64.0]
[obj.terrain]
data = "Terrains/Field.terrain"

[[obj]]
id = 41
name = "Stamper"
behaviours = ["Hello.Stamper"]
"#;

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

const STAMPER: &str = r#"using System.Numerics;
using Voxear;

namespace Hello;

public sealed class Stamper : Behaviour
{
	private static readonly Vector3 Hill = new(40f, 50f, 40f);
	private static readonly Vector3 Dome = new(-40f, 50f, -40f);

	private int frame;
	private byte[] kept = [];

	protected override void Update()
	{
		frame++;
		if (frame == 2)
		{
			Log.Info($"before {Terrain.HeightAt(Hill):0.00} {Terrain.HeightAt(Dome):0.00}");
			Log.Info($"hill {Terrain.Stamp(Hill, 8f, 3f)}, dome {Terrain.Stamp(Dome, 4f, 2f, MeshAsset.Sphere)}");
			Log.Info($"stamped {Terrain.HeightAt(Hill):0.00} {Terrain.HeightAt(Dome):0.00}");
			kept = Terrain.CaptureEdits();
			Log.Info($"captured {kept.Length} bytes");
			Terrain.Raise(Dome, 6f, 5f);
		}
		if (frame == 3)
		{
			Log.Info($"applied {Terrain.ApplyEdits(kept)}, {Terrain.HeightAt(Hill):0.00} {Terrain.HeightAt(Dome):0.00}");
		}
	}
}
"#;

#[test]
fn scripts_stamp_a_hill_and_a_meshs_top_and_put_them_back_from_their_bytes() {
    if voxear_scripting::find_dotnet().is_none() || !voxear_engine::core_assembly("Debug").is_file() {
        return eprintln!("skipping: needs .NET and the managed build");
    }
    let log = LogCapture::default();
    let _logging = tracing::subscriber::set_default(voxear_core::logging::capturing_only(log.clone()));
    let dir = hello_copy();
    std::fs::write(dir.path().join("Scripts/Stamper.cs"), STAMPER).unwrap();
    let file = TerrainFile { size: 128.0, resolution: 257, ..TerrainFile::default() };
    std::fs::create_dir_all(dir.path().join("Terrains")).unwrap();
    std::fs::write(dir.path().join("Terrains/Field.terrain"), file.to_text()).unwrap();
    let heights = Heightmap::from_fn(file.tiles(), file.tiles(), file.spacing(), |x, _| x * 0.1);
    std::fs::write(dir.path().join("Terrains/Field.heights"), voxear_terrain::file::write_heights(&heights, 0))
        .unwrap();
    let scene = dir.path().join("Scenes/Environment.scene");
    let text = std::fs::read_to_string(&scene).unwrap() + OBJS;
    std::fs::write(&scene, text).unwrap();
    let project = Project::open(dir.path()).unwrap();
    scripts::build(&project).unwrap();
    let mut engine = Engine::new();
    engine.set_scripts(scripts::start(&project).unwrap().expect("Hello has scripts"));
    let mut game = Game::new(project, engine).unwrap();
    game.start(None).unwrap();
    for _ in 0..6 {
        game.tick(1.0 / 60.0, None);
    }
    let lines: Vec<String> = log.lock().unwrap().lines.iter().map(|line| line.message.clone()).collect();
    let said = |text: &str| lines.iter().any(|line| line == text);
    // At x = 40, 104 m along the slope from its corner 2 m up: 12.4 m; at x = -40, 4.4 m.
    assert!(said("before 12.40 4.40"), "{lines:?}");
    assert!(said("hill True, dome True"), "{lines:?}");
    // Each its height up at its middle: the hill's picture and the ball's top are white there.
    assert!(said("stamped 15.40 6.40"), "{lines:?}");
    let bytes: usize =
        lines.iter().find_map(|line| line.strip_prefix("captured ")?.strip_suffix(" bytes")?.parse().ok()).unwrap();
    assert!(bytes < 160, "two stamps in {bytes} bytes");
    assert!(said("applied True, 15.40 6.40"), "the dome's top found again by its key: {lines:?}");
}
