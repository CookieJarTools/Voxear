//! `vox build` on a copy of the Hello sample, end to end: the scripts, the
//! content and the player, which then runs the game.

use std::{path::Path, process::Command};

use serde_json::Value;
use voxear_engine::build_profile;

/// A copy of Hello, inside the repository, where its scripts find the
/// engine to build against.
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
    dir
}

#[test]
fn the_scripts_build_on_their_own_and_a_broken_one_says_why() {
    if voxear_scripting::find_dotnet().is_none() {
        return eprintln!("skipping: needs .NET");
    }
    let dir = hello_copy();
    let vox = env!("CARGO_BIN_EXE_vox");
    let built = Command::new(vox).args(["scripts", "build"]).arg(dir.path()).output().unwrap();
    assert!(built.status.success(), "{}", String::from_utf8_lossy(&built.stderr));
    assert!(dir.path().join(".voxear/Scripts/Debug/Hello.Scripts.dll").is_file(), "built where vox run loads it");

    std::fs::write(dir.path().join("Scripts/Broken.cs"), "namespace Hello;

public class Broken { int x = ; }
").unwrap();
    let broken = Command::new(vox).args(["scripts", "build"]).arg(dir.path()).output().unwrap();
    assert!(!broken.status.success());
    let said = format!("{}{}", String::from_utf8_lossy(&broken.stdout), String::from_utf8_lossy(&broken.stderr));
    assert!(said.contains("Broken.cs"), "the error names the file: {said}");
}

#[test]
fn a_profile_builds_a_player_that_runs_the_game() {
    if voxear_scripting::find_dotnet().is_none() {
        return eprintln!("skipping: needs .NET");
    }
    let dir = hello_copy();
    build_profile::write_default_profiles(dir.path()).unwrap();
    // A gate whose door is required, and left empty in the scene, for the build's check to find.
    let gate = "using Voxear;\n\nnamespace Hello;\n\npublic sealed class Gate : Behaviour\n{\n\t[Required]\n\tpublic Obj Door;\n}\n";
    std::fs::write(dir.path().join("Scripts/Gate.cs"), gate).unwrap();
    let scene = dir.path().join("Scenes/Day.scene");
    let text = std::fs::read_to_string(&scene).unwrap();
    std::fs::write(&scene, format!("{text}\n[[obj]]\nid = 99\nname = \"Gate\"\nbehaviours = [\"Hello.Gate\"]\n"))
        .unwrap();
    // A demo: Release's settings, with one level, its own name, the development tools, and smaller bundles.
    let base = if cfg!(windows) { "Windows Release" } else { "Linux Release" };
    let demo = format!(
        "format = 1\nbase = \"{base}\"\n[levels]\ninclude = [\"Levels/Day.level\"]\n[player]\nproduct_name = \"Hello Demo\"\n\
         [development]\nenabled = true\n[content]\ncompression = \"zstd\"\n"
    );
    std::fs::write(build_profile::profile_path(dir.path(), "Demo"), demo).unwrap();

    let vox = env!("CARGO_BIN_EXE_vox");
    let built = Command::new(vox)
        .arg("build")
        .arg(dir.path())
        .args(["--profile", "Demo", "--progress", "json"])
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&built.stdout);
    let lines: Vec<Value> =
        stdout.lines().map(|line| serde_json::from_str(line).expect("every line is JSON")).collect();
    let stages: Vec<&str> =
        lines.iter().filter(|l| l["event"] == "stage").map(|l| l["stage"].as_str().unwrap()).collect();
    assert_eq!(stages, ["scripts", "content", "player"], "{stdout}");
    let finished = lines.last().unwrap();
    assert_eq!(finished["result"], "succeeded", "{stdout}");
    assert!(built.status.success());

    let output = Path::new(finished["output"].as_str().unwrap());
    assert_eq!(output, dir.path().join("Builds/Demo"));
    let program = Path::new(finished["program"].as_str().unwrap());
    assert_eq!(program.file_name().unwrap(), format!("Hello Demo{}", std::env::consts::EXE_SUFFIX).as_str());
    assert!(output.join("Data/Managed/Hello.Scripts.pdb").is_file(), "a development build keeps its symbols");
    // Apart from the editor's, which is built with VOXEAR_EDITOR, and only the game's own.
    let built = dir.path().join(".voxear/Scripts/Build/Debug");
    assert!(built.join("Hello.Scripts.dll").is_file(), "a build's scripts are built in a folder of their own");
    assert!(!built.join("Voxear.Core.dll").exists(), "where Voxear.Core is not built again");
    let report: Value =
        serde_json::from_str(&std::fs::read_to_string(output.join("build-report.json")).unwrap()).unwrap();
    assert_eq!(report["levels"], serde_json::json!(["Levels/Day.level"]), "only the level the profile ships");
    assert_eq!(report["development"], true);
    assert_eq!(report["compression"], "zstd", "the profile's compression, over the project's");
    let problems = report["problems"].as_array().unwrap();
    assert_eq!(problems.len(), 1, "{problems:?}");
    assert_eq!(problems[0]["file"], "Scenes/Day.scene");
    assert_eq!(
        (problems[0]["obj"].as_str(), problems[0]["message"].as_str()),
        (Some("Gate"), Some("Door is required"))
    );

    // The game keeps its log in the user's data folder, here a throwaway one, the run before's beside it.
    let data = tempfile::tempdir().unwrap();
    let run = || Command::new(program).args(["--headless", "--frames", "5"]).env("XDG_DATA_HOME", data.path()).output();
    let ran = run().unwrap();
    let log = String::from_utf8_lossy(&ran.stdout);
    assert!(ran.status.success(), "{log}{}", String::from_utf8_lossy(&ran.stderr));
    assert!(log.contains("Start    Spinner A (Spinner)"), "the scripts run: {log}");
    assert!(log.contains("ran 5 frames"), "{log}");
    if cfg!(target_os = "linux") {
        assert!(run().unwrap().status.success());
        let kept = data.path().join("Hello Demo");
        let text = std::fs::read_to_string(kept.join("player.log")).unwrap();
        assert!(text.contains("ran 5 frames") && !text.contains("\u{1b}["), "kept without colours: {text}");
        assert!(kept.join("player-prev.log").is_file(), "the run before's is kept beside it");
    }
}

/// Values a native build makes by reflection: a C# component a scene names
/// and a save keeps, and collections a scene sets or a save reads back,
/// declared as themselves or as interfaces.
const KEEPER: &str = r#"using System.Collections.Generic;
using System.Linq;
using System.Numerics;
using System.Threading.Tasks;
using Voxear;

namespace Hello;

[Saved]
public struct Charge : IComponent
{
	public float Amount;
}

public sealed class Keeper : Behaviour
{
	[Saved] public int[] Marks = [1, 2];
	[Saved] public IReadOnlyList<float> Weights = new List<float> { 0.5f };
	[Saved] public Dictionary<string, int> Counts = new() { ["a"] = 1 };
	[Saved] public List<Vector3> Points = [];
	[Saved] public ISet<long> Ids = new HashSet<long>();
	[Saved] public Queue<int> Line = new();
	public List<float> Speeds = [];
	public Ref<Prefab> Lamp;
}

public sealed class KeeperCheck : SystemBase
{
	private static int frame;
	private static int reportAt = -1;

	protected override void Update()
	{
		frame++;
		if (frame == 2)
		{
			_ = SaveAndLoad();
		}
		if (frame == reportAt)
		{
			Report("loaded back");
		}
	}

	private static async Task SaveAndLoad()
	{
		Report("from the scene");
		var keeper = Obj.Find("Keeper");
		var kept = keeper.GetBehaviour<Keeper>()!;
		keeper.Entity.Set(new Charge { Amount = 3 });
		(kept.Marks, kept.Weights, kept.Points, kept.Ids) = ([7, 8], new List<float> { 2.5f }, [new(1, 2, 3)], new HashSet<long> { 8 });
		kept.Counts["b"] = 2;
		kept.Line.Enqueue(7);
		Save.WriteScene("check", "Check");
		keeper.Entity.Set(new Charge { Amount = 9 });
		(kept.Marks, kept.Weights, kept.Points, kept.Ids) = ([], new List<float>(), [], new HashSet<long>());
		kept.Counts.Clear();
		kept.Line.Clear();
		await Save.LoadScene("check");
		reportAt = frame + 2;
	}

	private static void Report(string when)
	{
		var keeper = Obj.Find("Keeper");
		var kept = keeper.GetBehaviour<Keeper>()!;
		var charge = keeper.Entity.TryGet(out Charge found) ? found.Amount : -1;
		var counts = string.Join(" ", kept.Counts.OrderBy(pair => pair.Key).Select(pair => $"{pair.Key}={pair.Value}"));
		Log.Info($"{when}: charge {charge}, marks {string.Join(" ", kept.Marks)}, weights {string.Join(" ", kept.Weights)}, counts {counts}, points {string.Join(" ", kept.Points)}, ids {string.Join(" ", kept.Ids)}, line {string.Join(" ", kept.Line)}, speeds {string.Join(" ", kept.Speeds)}, lamp {kept.Lamp.Path}");
	}
}
"#;

#[test]
fn a_release_build_ships_its_scripts_as_native_code_with_no_il_to_decompile() {
    let platform = build_profile::host_platform();
    if voxear_scripting::find_dotnet().is_none() || voxear_engine::native_scripts::missing_toolchain(platform).is_some()
    {
        return eprintln!("skipping: needs .NET and a C toolchain");
    }
    let dir = hello_copy();
    build_profile::write_default_profiles(dir.path()).unwrap();
    std::fs::write(dir.path().join("Scripts/Keeper.cs"), KEEPER).unwrap();
    let scene = dir.path().join("Scenes/Day.scene");
    let keeper = "\n[[obj]]\nid = 98\nname = \"Keeper\"\nbehaviours = [\"Hello.Keeper\"]\ncomponents = [\"Hello.Charge\"]\n\
                  [obj.fields.\"Hello.Charge\"]\namount = 4.0\n[obj.fields.\"Hello.Keeper\"]\nspeeds = [1.5, 2.5]\n\
                  lamp = \"Prefabs/Lamp.prefab\"\n";
    std::fs::write(&scene, std::fs::read_to_string(&scene).unwrap() + keeper).unwrap();
    let built = Command::new(env!("CARGO_BIN_EXE_vox"))
        .arg("build")
        .arg(dir.path())
        .args(["--scripts", "native", "--progress", "json"])
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&built.stdout);
    assert!(built.status.success(), "{stdout}{}", String::from_utf8_lossy(&built.stderr));
    let finished: Value = serde_json::from_str(stdout.lines().last().unwrap()).unwrap();
    assert_eq!(finished["scripts"], "native", "{stdout}");
    let output = Path::new(finished["output"].as_str().unwrap());
    let library = voxear_engine::native_scripts::library_file(platform);
    assert!(output.join("Data/Managed").join(&library).is_file(), "the scripts' library ships");
    let with_il = voxear_engine::native_scripts::files_with_il(output).unwrap();
    assert!(with_il.is_empty(), "nothing a decompiler can read back as C#: {with_il:?}");

    // It plays as the assemblies do: Start runs, what the scene sets is read, and a save of the scene comes back.
    let data = tempfile::tempdir().unwrap();
    let program = Path::new(finished["program"].as_str().unwrap());
    let ran = Command::new(program)
        .args(["--headless", "--frames", "20"])
        .env("XDG_DATA_HOME", data.path())
        .env("VOXEAR_AUDIO", "off")
        .output()
        .unwrap();
    let log = String::from_utf8_lossy(&ran.stdout).into_owned() + &String::from_utf8_lossy(&ran.stderr);
    assert!(ran.status.success(), "{log}");
    assert!(log.contains("Start    Spinner A (Spinner)") && log.contains("ran 20 frames"), "the scripts run: {log}");
    assert!(!log.contains("WARN") && !log.contains("ERROR"), "nothing a build of assemblies does not say: {log}");
    let speeds = "speeds 1.5 2.5, lamp Prefabs/Lamp.prefab";
    assert!(
        log.contains(&format!(
            "from the scene: charge 4, marks 1 2, weights 0.5, counts a=1, points , ids , line , {speeds}"
        )),
        "{log}"
    );
    assert!(
        log.contains(&format!(
            "loaded back: charge 3, marks 7 8, weights 2.5, counts a=1 b=2, points <1, 2, 3>, ids 8, line 7, {speeds}"
        )),
        "{log}"
    );
}

#[test]
fn a_server_profile_builds_the_server_program_that_serves_the_game() {
    if voxear_scripting::find_dotnet().is_none() {
        return eprintln!("skipping: needs .NET");
    }
    let dir = hello_copy();
    build_profile::write_default_profiles(dir.path()).unwrap();
    let base = if cfg!(windows) { "Windows Release" } else { "Linux Release" };
    let server = format!("format = 1\nbase = \"{base}\"\ntarget = \"server\"\n[player]\nproduct_name = \"Hello Server\"\n");
    std::fs::write(build_profile::profile_path(dir.path(), "Server"), server).unwrap();
    let built = Command::new(env!("CARGO_BIN_EXE_vox"))
        .arg("build")
        .arg(dir.path())
        .args(["--profile", "Server", "--progress", "json"])
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&built.stdout);
    assert!(built.status.success(), "{stdout}{}", String::from_utf8_lossy(&built.stderr));
    let finished: Value = serde_json::from_str(stdout.lines().last().unwrap()).unwrap();
    let program = Path::new(finished["program"].as_str().unwrap());
    let shipped = std::fs::metadata(program).unwrap().len();
    let server = std::fs::metadata(env!("CARGO_BIN_EXE_voxear-server")).unwrap().len();
    assert_eq!(shipped, server, "the server program, not the player");

    let data = tempfile::tempdir().unwrap();
    let ran = Command::new(program)
        .args(["--port", "47796", "--frames", "30"])
        .env("XDG_DATA_HOME", data.path())
        .output()
        .unwrap();
    let log = String::from_utf8_lossy(&ran.stdout).into_owned() + &String::from_utf8_lossy(&ran.stderr);
    assert!(ran.status.success(), "{log}");
    assert!(log.contains("ready:") && log.contains("0.0.0.0:47796"), "it serves, on the port given: {log}");
    assert!(log.contains("ran 30 frames"), "{log}");
}
