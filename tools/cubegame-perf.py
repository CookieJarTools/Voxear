#!/usr/bin/env python3
"""Measures how fast CubeGame runs, the project kept as the engine's standing performance test.

    tools/cubegame-perf.py --vox target/my-build/release/vox            # both levels, render and editor
    tools/cubegame-perf.py --vox ... --only editor --level "Greywater Basin"
    tools/cubegame-perf.py --vox ... --save before.json
    tools/cubegame-perf.py --vox ... --compare before.json              # the same table beside the earlier run
    tools/cubegame-perf.py --vox ... --shoot --watch "Nav Agents"       # zombies shot too; one sample's worst frames

Each level is measured twice: as the game draws it (`vox render --profile-out`, 1080p) and as the editor plays it (a
headless `vox editor serve`, the Profiler's frames read for a while). The project is copied first, without its kept
voxel columns (`--baked` keeps them) or its link to an open editor, so the user's own CubeGame and editor are never
touched. The copy has a script of its own, Perf Hunt, which makes a loud noise at the player every two seconds so
that every horde near hunts them, and logs how many zombies walk and how near they are: the fight the levels are slow
in, without anyone playing.

What it prints, for each level and each way: the frame's CPU and GPU time (median, the 90th in 100, and the least),
the CPU samples that take most, the GPU passes, and the longest frames of the whole run, from the level's start or
the editor pressing Play: the moments the game stops, with what took most in each. The copy's import cache stays from
run to run, as a project's does; `--cold` starts without it, as a project opened for the first time. Take the least
of a GPU pass over a run as its own time: other programs on the same GPU slow single frames. Runs wait for
`target/gpu-render.lock`, as other GPU work does.

Its numbers move with what else the machine does: compare runs taken close together, and run each side twice.
"""

import argparse
import json
import os
import shutil
import statistics
import subprocess
import sys
import time
from collections import defaultdict
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
LEVELS = ["Zombie Ruins Test", "Greywater Basin"]

HUNT = """using System;
using System.Linq;
using System.Numerics;
using CubeGame.Common;
using CubeGame.Guns.Rules;
using CubeGame.Zombies;
using Voxear;

namespace CubeGame.PerfShots;

/// <summary>Performance runs only (tools/cubegame-perf.py): every two seconds a loud noise at the player, so every horde
/// within 200 m hunts them; logs how many zombies walk and how near.</summary>
public sealed class PerfHunt : Behaviour
{
	private float since = 1.5f;

	protected override void Update()
	{
		since += Time.Delta;
		var player = Obj.Find("Player");
		if (since < 2f || !player.IsValid)
		{
			return;
		}

		since = 0f;
		Noises.Make(player.WorldPosition, 200f);
		var zombies = Shootables.All.OfType<Zombie>().Where(zombie => !zombie.Down).Select(zombie => Vector3.Distance(zombie.Obj.WorldPosition, player.WorldPosition)).ToList();
		var nearest = zombies.Count > 0 ? zombies.Min() : float.NaN;
		Log.Info($"perf hunt: {Time.Elapsed:F0} s, {zombies.Count} zombies walking, {zombies.Count(d => d < 10f)} within 10 m, {zombies.Count(d => d < 40f)} within 40 m, the nearest {nearest:F0} m off");
	}
}
"""
HUNT_OBJ = '\n[[obj]]\nid = 9001\nname = "Perf Hunt"\nbehaviours = ["CubeGame.PerfShots.PerfHunt"]\n'

SHOOT = """using System.Linq;
using System.Numerics;
using CubeGame.Guns.Rules;
using CubeGame.Zombies;
using Voxear;

namespace CubeGame.PerfShots;

/// <summary>Performance runs only (tools/cubegame-perf.py --shoot): every few seconds a shot at the nearest zombie
/// standing within 60 m of the player, as the player's gun lands one, which sets its horde hunting.</summary>
public sealed class PerfShoot : Behaviour
{
	private float since;

	protected override void Update()
	{
		since += Time.Delta;
		var player = Obj.Find("Player");
		var every = float.TryParse(System.Environment.GetEnvironmentVariable("PERF_SHOOT_EVERY"), out var set) ? set : 3f;
		if (since < every || !player.IsValid)
		{
			return;
		}

		since = 0f;
		var at = player.WorldPosition;
		var zombie = Shootables.All.OfType<Zombie>().Where(zombie => !zombie.Down)
			.Where(zombie => Vector3.Distance(zombie.Obj.WorldPosition, at) < 60f)
			.MinBy(zombie => Vector3.Distance(zombie.Obj.WorldPosition, at));
		if (zombie is null)
		{
			return;
		}

		zombie.Hit(zombie.Middle, 20f);
		Log.Info($"perf shoot: {Time.Elapsed:F1} s, shot a zombie {Vector3.Distance(zombie.Obj.WorldPosition, at):F0} m off");
	}
}
"""
SHOOT_OBJ = '\n[[obj]]\nid = 9002\nname = "Perf Shoot"\nbehaviours = ["CubeGame.PerfShots.PerfShoot"]\n'
HUNT_SCENES = ["Scenes/Zombie Ruins Test.scene", "Scenes/Basin Zombies.scene"]


def copy_project(source: Path, work: Path, cold: bool, baked: bool, shoot: bool = False) -> Path:
    """A copy of the project to measure, with Perf Hunt added, and Perf Shoot where `shoot`; made again from the source
    each run. The copy's import cache stays from run to run, as a project's does from session to session, unless
    `cold`; its kept voxel columns are copied only where `baked`."""
    copy = work / "CubeGame"
    work.mkdir(parents=True, exist_ok=True)
    left_out = ["--exclude=.voxear/Editor", "--exclude=.voxear/Backups", "--exclude=.git"]
    if not baked:
        left_out.append("--exclude=.voxear/VoxelColumns")
    if cold:
        shutil.rmtree(copy / ".voxear" / "ImportCache", ignore_errors=True)
    else:
        left_out.append("--exclude=.voxear/ImportCache")
    subprocess.run(["rsync", "-a", "--delete", *left_out, f"{source}/", f"{copy}/"], check=True)
    # Calls to the copy must not reach an editor open on the user's own project.
    shutil.rmtree(copy / ".voxear" / "Editor", ignore_errors=True)
    (copy / "Scripts" / "PerfShots").mkdir(exist_ok=True)
    (copy / "Scripts" / "PerfShots" / "PerfHunt.cs").write_text(HUNT)
    for scene in HUNT_SCENES:
        path = copy / scene
        if path.exists() and "Perf Hunt" not in path.read_text():
            path.write_text(path.read_text() + HUNT_OBJ)
    if shoot:
        (copy / "Scripts" / "PerfShots" / "PerfShoot.cs").write_text(SHOOT)
        for scene in HUNT_SCENES:
            path = copy / scene
            if path.exists() and "Perf Shoot" not in path.read_text():
                path.write_text(path.read_text() + SHOOT_OBJ)
    return copy


def gpu_lock() -> Path:
    """The lock every checkout's GPU work waits on: in the main checkout's target folder, a worktree's too."""
    common = subprocess.run(["git", "rev-parse", "--git-common-dir"], cwd=ROOT, capture_output=True, text=True).stdout.strip()
    main = (ROOT / common).resolve().parent if common else ROOT
    return main / "target" / "gpu-render.lock"


def locked(command, **kwargs):
    return subprocess.run(["flock", "-o", str(gpu_lock()), *command], **kwargs)


def environment():
    return dict(os.environ, VOXEAR_AUDIO="off")


def render(vox, copy, level, frames, out: Path):
    """The level as the game draws it, every frame's samples saved: every frame after it loaded."""
    json_out = out / f"render-{level}.json"
    command = [vox, "render", str(copy), "--level", f"Levels/{level}.level", "--width", "1920", "--height", "1080",
               "--frames", str(frames), "--profile", "--profile-out", str(json_out), "--out", str(out / f"render-{level}.png")]
    with open(out / f"render-{level}.log", "w") as log:
        locked(command, stdout=log, stderr=log, env=environment(), check=False)
    frames = json.loads(json_out.read_text())["frames"] if json_out.exists() else []
    return [frame for frame in frames if not frame.get("loading")]


def editor(vox, copy, level, settle, read, out: Path, after_play=()):
    """The level as the editor plays it, opened and played: the frames from when it starts playing, and the first of
    those `settle` seconds after it started, from which the Profiler is read for `read` more. `after_play` are calls
    made once it plays, each a list of a call's name and arguments."""
    env = environment()
    log = open(out / f"editor-{level}.log", "w")

    def call(*args, timeout=600):
        done = subprocess.run([vox, "editor", "call", "--project", str(copy), *args], capture_output=True, text=True,
                              env=env, timeout=timeout)
        try:
            return json.loads(done.stdout)
        except json.JSONDecodeError:
            return {"error": done.stdout + done.stderr}

    serve = ["flock", "-o", str(gpu_lock()), vox, "editor", "serve", "--project", str(copy), "--width", "1920",
             "--height", "1080", "--rate", "0"]
    server = subprocess.Popen(serve, stdout=log, stderr=log, env=env)
    frames = {}
    try:
        # Until the editor answers, however long other GPU work keeps the lock.
        while "error" in call("profiler.frames", "limit=1") and server.poll() is None:
            time.sleep(1)
        call("level.open", f"level=Levels/{level}.level", "discard=true")
        time.sleep(20)
        after = call("profiler.frames", "limit=1").get("next")
        call("play")
        for made in after_play:
            call(*made)
        started, settled = time.time(), None
        while time.time() < started + settle + read:
            answer = call("profiler.frames", "limit=300", *([] if after is None else [f"after={after}"]))
            for frame in answer.get("frames", []):
                frames[frame["frame"]] = frame
            after = answer.get("next", after)
            if settled is None and time.time() >= started + settle:
                settled = max(frames, default=0)
            time.sleep(0.5)
    finally:
        call("stop")
        call("editor.quit", timeout=120)
        try:
            server.wait(60)
        except subprocess.TimeoutExpired:
            server.kill()
    found = [frames[number] for number in sorted(frames)]
    (out / f"editor-{level}.json").write_text(json.dumps({"frames": found}))
    # From the first frame the game plays in, as the render's frames are from when the level loaded.
    playing = next((at for at, frame in enumerate(found) if any(s["name"] == "Game" for s in frame["samples"])), 0)
    return found[playing:], [frame for frame in found if frame["frame"] > (settled or 0)]


def summary(frames):
    """Each figure's median, 90th in 100 and least over the frames, and each sample's and pass's median."""
    def spread(values):
        values = sorted(values)
        if not values:
            return {}
        return {"median": statistics.median(values), "p90": values[int(len(values) * 0.9)], "least": values[0]}

    samples, passes = defaultdict(list), defaultdict(list)
    for frame in frames:
        stack, seen = [], defaultdict(float)
        for sample in frame.get("samples", []):
            stack = stack[: sample["depth"]] + [sample["name"]]
            seen[" / ".join(stack)] += sample["ms"]
        for name in set(seen) | set(samples):
            samples[name].append(seen.get(name, 0.0))
        gpu = defaultdict(float)
        for done in frame.get("gpu", []):
            gpu[done["pass"]] += done["ms"]
        for name, ms in gpu.items():
            passes[name].append(ms)
    return {
        "frames": len(frames),
        "cpu": spread([frame["cpu_ms"] for frame in frames]),
        "gpu": spread([frame["gpu_ms"] for frame in frames if frame.get("gpu_ms", 0) > 0]),
        "samples": {name: statistics.median(values) for name, values in samples.items()},
        "passes": {name: min(values) for name, values in passes.items()},
    }


def watched(frames, name):
    """One sample's time in each frame, wherever it is in the frame's tree: its worst, 99th and 90th in 100, median,
    and in how many frames it took over 10 ms."""
    values = sorted(sum(sample["ms"] for sample in frame.get("samples", []) if sample["name"] == name)
                    for frame in frames)
    if not values:
        return {}
    at = lambda share: values[min(len(values) - 1, int(len(values) * share))]
    return {"worst": values[-1], "p99": at(0.99), "p90": at(0.9), "median": statistics.median(values),
            "over 10 ms": sum(1 for value in values if value > 10.0)}


def hitches(frames, count=3):
    """The longest frames of a run past its first few, each with what took most in it: what stops the game for a
    moment, as the first of a kind of zombie coming does."""
    worst = sorted(frames[5:], key=lambda frame: -frame["cpu_ms"])[:count]
    found = []
    for frame in sorted(worst, key=lambda frame: frame["frame"]):
        stack, took = [], defaultdict(float)
        for sample in frame.get("samples", []):
            stack = stack[: sample["depth"]] + [sample["name"]]
            took[" / ".join(stack)] += sample["ms"]
        # The deepest samples that took most, rather than every frame's Update round them.
        deepest = [name for name in took if not any(other.startswith(name + " / ") and took[other] > 0.5 * took[name]
                                                    for other in took)]
        top = sorted(deepest, key=lambda name: -took[name])[:3]
        found.append({"frame": frame["frame"], "ms": frame["cpu_ms"], "gpu_ms": frame.get("gpu_ms", 0.0),
                      "top": [(name, took[name]) for name in top]})
    return found


def show(name, now, before):
    print(f"\n{name}: {now['frames']} frames")
    for figure in ("cpu", "gpu"):
        line = "  ".join(f"{key} {value:6.2f}" for key, value in now[figure].items())
        was = before.get(figure, {}) if before else {}
        was = f"   (was median {was['median']:.2f})" if was else ""
        print(f"  {figure.upper()} ms  {line}{was}")
    old = before.get("samples", {}) if before else {}
    print("  CPU samples, median ms a frame:")
    for sample, ms in sorted(now["samples"].items(), key=lambda kv: -kv[1])[:20]:
        was = f"  (was {old[sample]:.2f})" if sample in old else ""
        print(f"    {ms:7.3f}  {sample}{was}")
    old = before.get("passes", {}) if before else {}
    print("  GPU passes, least ms:")
    for done, ms in sorted(now["passes"].items(), key=lambda kv: -kv[1])[:10]:
        was = f"  (was {old[done]:.2f})" if done in old else ""
        print(f"    {ms:7.3f}  {done}{was}")
    old = [hitch["ms"] for hitch in before.get("hitches", [])] if before else []
    for name, figures in now.get("watched", {}).items():
        was = before.get("watched", {}).get(name) if before else None
        line = "  ".join(f"{key} {value:.2f}" if isinstance(value, float) else f"{key} {value}" for key, value in figures.items())
        print(f"  {name}, ms a frame over the whole run:  {line}")
        if was:
            print("    (was " + "  ".join(f"{key} {value:.2f}" if isinstance(value, float) else f"{key} {value}" for key, value in was.items()) + ")")
    print("  Longest frames:" + (f"  (were {', '.join(f'{ms:.0f}' for ms in old)} ms)" if old else ""))
    for hitch in now.get("hitches", []):
        took = "; ".join(f"{name} {ms:.1f}" for name, ms in hitch["top"])
        gpu = f" (GPU {hitch['gpu_ms']:.1f})" if hitch.get("gpu_ms") else ""
        print(f"    {hitch['ms']:7.1f} ms{gpu}  frame {hitch['frame']}: {took}")


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--vox", required=True, help="the vox to measure, a release build")
    parser.add_argument("--project", default="/run/media/jeo/Speed/Dev/CubeGame", help="CubeGame's folder, copied, never changed")
    parser.add_argument("--work", default=str(gpu_lock().parent / "cubegame-perf-work"), help="where the copy and the results go")
    parser.add_argument("--level", action="append", help="a level to measure, by its name; both when left out")
    parser.add_argument("--only", choices=["render", "editor"], help="measure one way only")
    parser.add_argument("--frames", type=int, default=2400, help="frames to render; the last 600 are measured")
    parser.add_argument("--cold", action="store_true", help="start without the copy's import cache, as a first run")
    parser.add_argument("--baked", action="store_true", help="copy the project's kept voxel columns too, as its editor reads them")
    parser.add_argument("--settle", type=float, default=30, help="seconds the editor plays before it is read")
    parser.add_argument("--read", type=float, default=25, help="seconds the editor's Profiler is read for")
    parser.add_argument("--save", help="write the summaries here, to compare against later")
    parser.add_argument("--compare", help="a file --save wrote, shown beside this run")
    parser.add_argument("--shoot", action="store_true", help="shoot the nearest zombie every few seconds too "
                        "(PERF_SHOOT_EVERY seconds, 3 when unset), as the player does")
    parser.add_argument("--watch", action="append", default=[], help="a CPU sample, as \"Nav Agents\", whose worst, "
                        "99th in 100 and median over every frame of the run are shown")
    args = parser.parse_args()

    work = Path(args.work)
    copy = copy_project(Path(args.project), work, args.cold, args.baked, args.shoot)
    out = work / "out"
    out.mkdir(exist_ok=True)
    before = json.loads(Path(args.compare).read_text()) if args.compare else {}
    results = {}
    for level in args.level or LEVELS:
        if args.only in (None, "render"):
            frames = render(args.vox, copy, level, args.frames, out)
            results[f"{level}, render"] = dict(summary(frames[-600:]), hitches=hitches(frames),
                                               watched={name: watched(frames[5:], name) for name in args.watch})
            show(f"{level}, render", results[f"{level}, render"], before.get(f"{level}, render"))
        if args.only in (None, "editor"):
            played, settled = editor(args.vox, copy, level, args.settle, args.read, out)
            results[f"{level}, editor"] = dict(summary(settled), hitches=hitches(played),
                                               watched={name: watched(played[5:], name) for name in args.watch})
            show(f"{level}, editor", results[f"{level}, editor"], before.get(f"{level}, editor"))
    if args.save:
        Path(args.save).write_text(json.dumps(results, indent=1))
    print(f"\nlogs, pictures and every frame: {out}")


if __name__ == "__main__":
    sys.exit(main())
