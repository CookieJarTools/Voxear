#!/usr/bin/env python3
"""Measures how fast Natural World runs: the island demo of terrain, plants, rivers and sea.

    tools/natural-world-perf.py --vox target/my-build/release/vox            # render and editor
    tools/natural-world-perf.py --vox ... --only render --frames 1800
    tools/natural-world-perf.py --vox ... --save before.json
    tools/natural-world-perf.py --vox ... --compare before.json              # the same table beside the earlier run

The main level is measured as the game draws it (`vox render --profile-out`, 1080p, the explorer standing where the
scene puts them) and as the editor plays it, with the explorer walking up the island by its `explorer.walk` call, so
the plants, streams and ground ahead come into reach as they would for a player. The project is copied first, without
its link to an open editor, so the user's own project and editor are never touched; the copy keeps its import cache
from run to run unless `--cold`.

What it prints is what tools/cubegame-perf.py prints, from the same code: the CPU and GPU time a frame (median, 90th
in 100, least), the CPU samples and GPU passes that take most, and the longest frames of the whole run, each with what
took most in it. Runs wait for `target/gpu-render.lock` themselves: never run this under flock.
"""

import argparse
import importlib.util
import json
import shutil
import subprocess
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
spec = importlib.util.spec_from_file_location("cubegame_perf", HERE / "cubegame-perf.py")
perf = importlib.util.module_from_spec(spec)
spec.loader.exec_module(perf)

LEVEL = "Main"
# North-east up the island from where the explorer starts, at a run, so new ground comes into reach.
WALK = [["explorer.walk", "heading=20", "speed=3.6"]]


def copy_project(source: Path, work: Path, cold: bool) -> Path:
    copy = work / "Natural World"
    work.mkdir(parents=True, exist_ok=True)
    left_out = ["--exclude=.voxear/Editor", "--exclude=.voxear/Backups", "--exclude=.git"]
    if cold:
        shutil.rmtree(copy / ".voxear" / "ImportCache", ignore_errors=True)
    else:
        left_out.append("--exclude=.voxear/ImportCache")
    subprocess.run(["rsync", "-a", "--delete", *left_out, f"{source}/", f"{copy}/"], check=True)
    # Calls to the copy must not reach an editor open on the user's own project.
    shutil.rmtree(copy / ".voxear" / "Editor", ignore_errors=True)
    return copy


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--vox", required=True, help="the vox to measure, a release build")
    parser.add_argument("--project", default="/run/media/jeo/Speed/Dev/Natural World", help="copied, never changed")
    parser.add_argument("--work", default=str(perf.gpu_lock().parent / "natural-world-perf-work"),
                        help="where the copy and the results go")
    parser.add_argument("--only", choices=["render", "editor"], help="measure one way only")
    parser.add_argument("--frames", type=int, default=1800, help="frames to render; the last 600 are measured")
    parser.add_argument("--cold", action="store_true", help="start without the copy's import cache, as a first run")
    parser.add_argument("--settle", type=float, default=20, help="seconds the editor plays before it is read")
    parser.add_argument("--read", type=float, default=30, help="seconds the editor's Profiler is read for")
    parser.add_argument("--stand", action="store_true", help="the explorer stands still in the editor too")
    parser.add_argument("--worst", type=int, default=8, help="how many of the longest frames to list")
    parser.add_argument("--save", help="write the summaries here, to compare against later")
    parser.add_argument("--compare", help="a file --save wrote, shown beside this run")
    args = parser.parse_args()

    copy = copy_project(Path(args.project), Path(args.work), args.cold)
    out = Path(args.work) / "out"
    out.mkdir(exist_ok=True)
    before = json.loads(Path(args.compare).read_text()) if args.compare else {}
    results = {}
    if args.only in (None, "render"):
        frames = perf.render(args.vox, copy, LEVEL, args.frames, out)
        name = f"{LEVEL}, render"
        results[name] = dict(perf.summary(frames[-600:]), hitches=perf.hitches(frames, args.worst))
        perf.show(name, results[name], before.get(name))
    if args.only in (None, "editor"):
        walk = [] if args.stand else WALK
        played, settled = perf.editor(args.vox, copy, LEVEL, args.settle, args.read, out, walk)
        name = f"{LEVEL}, editor"
        results[name] = dict(perf.summary(settled), hitches=perf.hitches(played, args.worst))
        perf.show(name, results[name], before.get(name))
    if args.save:
        Path(args.save).write_text(json.dumps(results, indent=1))
    print(f"\nlogs, pictures and every frame: {out}")


if __name__ == "__main__":
    sys.exit(main())
