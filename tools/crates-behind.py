#!/usr/bin/env python3
"""The crates with a newer version, as Markdown; nothing when all are at their latest.

Dependabot passes over a crate pinned with `=`, and reads only those named in a Cargo.toml."""

import json
import re
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
HELD = re.compile(r"^\s*Unchanged (\S+) v(\S+) \(available: v([^,)\s]+)", re.M)
FREE = re.compile(r"^\s*Updating (\S+) v(\S+) -> v(\S+)", re.M)


def cargo(*args: str) -> subprocess.CompletedProcess:
    return subprocess.run(["cargo", *args], cwd=ROOT, capture_output=True, text=True, check=True)


def named_here() -> set[str]:
    packages = json.loads(cargo("metadata", "--no-deps", "--format-version", "1").stdout)["packages"]
    return {dependency["name"] for package in packages for dependency in package["dependencies"]}


def lines(crates: list[tuple[str, str, str]]) -> str:
    return "\n".join(f"- `{name}` {now} → {newest}" for name, now, newest in crates)


def folded(title: str, crates: list[tuple[str, str, str]]) -> str:
    return f"<details><summary>{title} ({len(crates)})</summary>\n\n{lines(crates)}\n\n</details>"


def main() -> int:
    said = cargo("update", "--dry-run", "--verbose").stderr
    ours = named_here()
    held, free = sorted(set(HELD.findall(said))), sorted(set(FREE.findall(said)))
    pinned = [crate for crate in held if crate[0] in ours]
    others = [crate for crate in held if crate[0] not in ours]

    parts = []
    if pinned:
        parts.append(f"**Held back by the version in our Cargo.toml**\n\n{lines(pinned)}")
    if others:
        parts.append(folded("Held back by another crate", others))
    if free:
        parts.append(folded("<code>cargo update</code> takes these", free))
    if parts:
        print("\n\n".join(parts))
    return 0


if __name__ == "__main__":
    sys.exit(main())
