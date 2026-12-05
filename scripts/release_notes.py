"""Prints the CHANGELOG.md section of a version (Keep a Changelog format).

Usage: release_notes.py X.Y.Z
"""

import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent


def extract(changelog: str, version: str) -> str | None:
    heading = re.compile(r"^## \[(?P<version>[^\]]+)\]", re.MULTILINE)
    matches = list(heading.finditer(changelog))
    for index, match in enumerate(matches):
        if match.group("version") == version:
            start = changelog.index("\n", match.start()) + 1
            end = matches[index + 1].start() if index + 1 < len(matches) else len(changelog)
            body = changelog[start:end]
            # Drop link reference definitions that close the file.
            body = re.sub(r"^\[[^\]]+\]: \S+\s*$", "", body, flags=re.MULTILINE)
            return body.strip()
    return None


def main() -> None:
    if len(sys.argv) != 2:
        print("usage: release_notes.py X.Y.Z", file=sys.stderr)
        sys.exit(2)
    version = sys.argv[1]
    notes = extract((ROOT / "CHANGELOG.md").read_text(encoding="utf-8"), version)
    if not notes:
        print(f"::error::CHANGELOG.md has no section for version {version}", file=sys.stderr)
        sys.exit(1)
    # The notes contain non-ASCII characters (arrows, accents): always write UTF-8, whatever
    # the console encoding of the runner (cp1252 on Windows).
    sys.stdout.buffer.write(notes.encode("utf-8") + b"\n")
    sys.stdout.flush()


if __name__ == "__main__":
    main()
