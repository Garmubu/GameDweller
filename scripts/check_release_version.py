"""Validates the version of a `release/X.Y.Z` branch.

Prints `version=X.Y.Z` (GitHub Actions output format) when the branch name holds a valid
Semantic Version that matches the version declared in Cargo.toml (workspace),
src-tauri/tauri.conf.json and package.json. Exits with an error otherwise.
"""

import json
import re
import sys
import tomllib
from pathlib import Path

SEMVER = re.compile(
    r"^(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)"
    r"(?:-((?:0|[1-9]\d*|\d*[a-zA-Z-][0-9a-zA-Z-]*)(?:\.(?:0|[1-9]\d*|\d*[a-zA-Z-][0-9a-zA-Z-]*))*))?"
    r"(?:\+([0-9a-zA-Z-]+(?:\.[0-9a-zA-Z-]+)*))?$"
)

ROOT = Path(__file__).resolve().parent.parent


def fail(message: str) -> None:
    print(f"::error::{message}", file=sys.stderr)
    sys.exit(1)


def main() -> None:
    if len(sys.argv) != 2:
        fail("usage: check_release_version.py <branch name>")
    branch = sys.argv[1]
    prefix = "release/"
    if not branch.startswith(prefix):
        fail(f"'{branch}' is not a release branch (expected release/X.Y.Z)")
    version = branch[len(prefix):]
    if not SEMVER.match(version):
        fail(f"'{version}' is not a valid Semantic Version")

    with open(ROOT / "Cargo.toml", "rb") as handle:
        cargo = tomllib.load(handle)["workspace"]["package"]["version"]
    tauri = json.loads((ROOT / "src-tauri" / "tauri.conf.json").read_text(encoding="utf-8"))["version"]
    package = json.loads((ROOT / "package.json").read_text(encoding="utf-8"))["version"]

    declared = {
        "Cargo.toml": cargo,
        "src-tauri/tauri.conf.json": tauri,
        "package.json": package,
    }
    mismatches = [f"{name} declares {value}" for name, value in declared.items() if value != version]
    if mismatches:
        fail(f"branch version {version} does not match: " + "; ".join(mismatches))

    print(f"version={version}")


if __name__ == "__main__":
    main()
