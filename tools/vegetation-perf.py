#!/usr/bin/env python3
"""Times the vegetation stress test: samples/Stress's Vegetation level, a meadow, a field of crops and a forest.

    tools/vegetation-perf.py --vox target/my-build/release/vox                 # every view
    tools/vegetation-perf.py --vox ... --view crops --view flight
    tools/vegetation-perf.py --vox ... --save before.json
    tools/vegetation-perf.py --vox ... --compare before.json                   # the same table beside the earlier run

Each view is `vox render --profile-out` at 1920×1080 through one of the level's cameras, still or flying a fixed path,
the GPU's passes timed over the last 60 frames, each pass's least taken as its own time: other programs on the same
GPU slow single frames. The renderer's CPU is its `Record Passes` sample, the least and the median over the same frames,
and `Foliage` the part of it that gathers plants. The plant counts are the renderer's for the last frame, as
`foliage.stats` gives them.

The sample is copied first, without its link to an open editor, so the checkout and any editor open on it are never
touched; the copy's import cache stays from run to run. Runs wait for `target/gpu-render.lock`, as other GPU work
does. Compare runs taken close together, and run each side twice.
"""

import argparse
import json
import os
import shutil
import statistics
import subprocess
import sys
from collections import defaultdict
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
LEVEL = "Levels/Vegetation.level"
# Each view: its camera, how many frames, and how fast it flies along x, y and z, in metres a second.
VIEWS = {
    "meadow": ("Meadow Camera", 240, None),
    "crops": ("Crops Camera", 240, None),
    "forest": ("Forest Camera", 240, None),
    "flight": ("Flight Camera", 600, "0,0,8"),
}
TIMED = 60


def gpu_lock() -> Path:
    """The lock every checkout's GPU work waits on: in the main checkout's target folder, a worktree's too."""
    common = subprocess.run(["git", "rev-parse", "--git-common-dir"], cwd=ROOT, capture_output=True, text=True).stdout.strip()
    main = (ROOT / common).resolve().parent if common else ROOT
    return main / "target" / "gpu-render.lock"


def copy_sample(work: Path) -> Path:
    copy = work / "Stress"
    work.mkdir(parents=True, exist_ok=True)
    # The copy's own .voxear, its import cache among it, is kept from run to run and never copied over.
    left_out = ["--exclude=/.voxear/"]
    subprocess.run(["rsync", "-a", "--delete", *left_out, f"{ROOT / 'samples' / 'Stress'}/", f"{copy}/"], check=True)
    # Calls to the copy must not reach an editor open on the checkout's sample.
    shutil.rmtree(copy / ".voxear" / "Editor", ignore_errors=True)
    return copy


def render(vox, copy, view, out: Path, extra):
    camera, frames, fly = VIEWS[view]
    json_out = out / f"{view}.json"
    json_out.unlink(missing_ok=True)
    command = [vox, "render", str(copy), "--level", LEVEL, "--camera", camera, "--width", "1920", "--height", "1080",
               "--frames", str(frames), "--profile", "--profile-out", str(json_out), "--out", str(out / f"{view}.png")]
    if fly:
        command += ["--fly", fly]
    command += extra
    env = dict(os.environ, VOXEAR_AUDIO="off")
    with open(out / f"{view}.log", "w") as log:
        subprocess.run(["flock", "-o", str(gpu_lock()), *command], stdout=log, stderr=log, env=env, check=False)
    if not json_out.exists():
        sys.exit(f"{view}: vox render wrote no profile; see {out / f'{view}.log'}")
    saved = json.loads(json_out.read_text())
    frames = [frame for frame in saved["frames"] if not frame.get("loading")]
    return frames[-TIMED:]


def took(frame, wanted):
    """How long the samples named `wanted` took in a frame, wherever they ran."""
    return sum(sample["ms"] for sample in frame.get("samples", []) if sample["name"] == wanted)


def summary(frames):
    passes = defaultdict(list)
    for frame in frames:
        gpu = defaultdict(float)
        for done in frame.get("gpu", []):
            gpu[done["pass"]] += done["ms"]
        for name, ms in gpu.items():
            passes[name].append(ms)
    least = {name: min(values) for name, values in passes.items()}

    def group(*words):
        return sum(ms for name, ms in least.items() if any(word in name.lower() for word in words))

    render_ms = [took(frame, "Record Passes") for frame in frames]
    foliage_ms = [took(frame, "Foliage") for frame in frames]
    return {
        "frames": len(frames),
        "gpu frame": min(frame["gpu_ms"] for frame in frames),
        "depth": group("depth (", "depth prepass"),
        "shading": group("opaque", "two-sided"),
        "shadows": group("shadow"),
        "render cpu": min(render_ms),
        "render cpu, median": statistics.median(render_ms),
        "foliage cpu": min(foliage_ms),
        "foliage cpu, median": statistics.median(foliage_ms),
        "plants": frames[-1].get("plants", {}),
        "passes": least,
    }


def show(view, now, before):
    print(f"\n{view}: least of {now['frames']} frames")
    before = before or {}
    for key in ("gpu frame", "depth", "shading", "shadows", "render cpu", "render cpu, median", "foliage cpu",
                "foliage cpu, median"):
        was = f"   (was {before[key]:.3f})" if key in before else ""
        print(f"  {key:<20} {now[key]:8.3f} ms{was}")
    plants = now["plants"]
    if plants:
        print("  plants: " + ", ".join(f"{key} {value}" for key, value in plants.items() if not isinstance(value, dict)))
    print("  GPU passes, least ms:")
    old = before.get("passes", {})
    for name, ms in sorted(now["passes"].items(), key=lambda kv: -kv[1])[:12]:
        was = f"  (was {old[name]:.3f})" if name in old else ""
        print(f"    {ms:7.3f}  {name}{was}")


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--vox", required=True, help="the vox to measure, a release build")
    parser.add_argument("--work", default=str(gpu_lock().parent / "vegetation-perf-work"), help="where the copy and results go")
    parser.add_argument("--view", action="append", choices=list(VIEWS), help="a view to time; every one when left out")
    parser.add_argument("--save", help="write the summaries here, to compare against later")
    parser.add_argument("--compare", help="a file --save wrote, shown beside this run")
    parser.add_argument("extra", nargs="*", help="more arguments for vox render, after --, as -- --no-mesh-shaders")
    args = parser.parse_args()

    work = Path(args.work)
    copy = copy_sample(work)
    out = work / "out"
    out.mkdir(exist_ok=True)
    before = json.loads(Path(args.compare).read_text()) if args.compare else {}
    results = {}
    for view in args.view or list(VIEWS):
        results[view] = summary(render(args.vox, copy, view, out, args.extra))
        show(view, results[view], before.get(view))
    if args.save:
        Path(args.save).write_text(json.dumps(results, indent=1))
    print(f"\nlogs, pictures and every frame: {out}")


if __name__ == "__main__":
    sys.exit(main())
