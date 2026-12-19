#!/usr/bin/env python3
"""Works out the engine's version from the milestones done in docs/ROADMAP.md.

    tools/milestone-version.py           # prints the version the roadmap gives
    tools/milestone-version.py --check   # fails when Cargo.toml's version differs
    tools/milestone-version.py --write   # sets it in Cargo.toml and Cargo.lock

The version is 0.<N>.<patch>, where M<N> is the last milestone that is done (✅) with every milestone before it
done too: finishing M9 while M8 is open leaves it where it was. A milestone marked continuous (the editor, M3) is
never finished and does not hold it back. Once M12 is done that way it is 1.0.<patch>. The patch is kept while
the minor stays the same and goes back to 0 when it moves, so a stable release between milestones can still raise
it by hand. Nightlies and betas add their own tag after it (see .github/workflows/release.yml).
"""

import argparse
import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
ROADMAP = ROOT / "docs" / "ROADMAP.md"
CARGO = ROOT / "Cargo.toml"
LOCK = ROOT / "Cargo.lock"
LAST = 12

HEADING = re.compile(r"^## M(\d+) — .*$", re.MULTILINE)
WORKSPACE_VERSION = re.compile(r'^(\[workspace\.package\]\n(?:.*\n)*?version = ")([^"]+)(")', re.MULTILINE)


def done_in_order() -> int:
    """The last milestone done with every one before it done, or -1."""
    headings = {int(m.group(1)): m.group(0) for m in HEADING.finditer(ROADMAP.read_text(encoding="utf-8"))}
    last = -1
    for number in range(LAST + 1):
        heading = headings.get(number, "")
        if "(continuous)" in heading:
            continue
        if "✅" not in heading:
            break
        last = number
    return last


def current() -> str:
    match = WORKSPACE_VERSION.search(CARGO.read_text(encoding="utf-8"))
    if not match:
        sys.exit("No version under [workspace.package] in Cargo.toml")
    return match.group(2)


def wanted(now: str) -> str:
    done = done_in_order()
    major, minor = (1, 0) if done == LAST else (0, max(done, 0))
    parts = now.split("-")[0].split(".")
    same = len(parts) == 3 and parts[0] == str(major) and parts[1] == str(minor)
    patch = parts[2] if same else "0"
    return f"{major}.{minor}.{patch}"


def write(old: str, new: str) -> None:
    cargo = CARGO.read_text(encoding="utf-8")
    CARGO.write_text(WORKSPACE_VERSION.sub(rf"\g<1>{new}\g<3>", cargo, count=1), encoding="utf-8")
    # The workspace's own crates are the lock's entries with no source line.
    entry = re.compile(r'(\[\[package\]\]\nname = "[^"]+"\nversion = ")' + re.escape(old) + r'("\n(?!source))')
    lock = LOCK.read_text(encoding="utf-8")
    LOCK.write_text(entry.sub(rf"\g<1>{new}\g<2>", lock), encoding="utf-8")


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    action = parser.add_mutually_exclusive_group()
    action.add_argument("--check", action="store_true", help="fail when Cargo.toml's version differs")
    action.add_argument("--write", action="store_true", help="set the version in Cargo.toml and Cargo.lock")
    args = parser.parse_args()

    now = current()
    version = wanted(now)
    if args.check and version != now:
        sys.exit(f"Cargo.toml has {now}; the roadmap gives {version}. Run tools/milestone-version.py --write")
    if args.write and version != now:
        write(now, version)
        print(f"{now} -> {version}")
        return
    print(version)


if __name__ == "__main__":
    main()
