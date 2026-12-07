"""Writes the instruction files of the AI assistants from AGENTS.md.

AGENTS.md is the single source. Each assistant reads its own file at the root of the
repository (or in .github for GitHub Copilot), so the same text is copied there:

    python scripts/sync_agent_docs.py          # write the copies
    python scripts/sync_agent_docs.py --check  # fail when a copy is out of date (CI)
"""

from __future__ import annotations

import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
SOURCE = ROOT / "AGENTS.md"

# File read by each assistant (AGENTS.md itself is read by Codex, Cursor, Windsurf, Zed,
# Jules, Aider and the Copilot coding agent).
TARGETS = {
    "CLAUDE.md": "Claude Code",
    "GEMINI.md": "Gemini CLI",
    ".github/copilot-instructions.md": "GitHub Copilot",
}

HEADER = (
    "<!-- Generated from AGENTS.md by scripts/sync_agent_docs.py for {assistant}. "
    "Edit AGENTS.md, then run the script. -->\n\n"
)


def expected(assistant: str, source: str) -> str:
    return HEADER.format(assistant=assistant) + source


def read(path: Path) -> str:
    # Line endings may be converted on checkout (Windows): compare the text only.
    return path.read_text(encoding="utf-8").replace("\r\n", "\n")


def main() -> int:
    check = "--check" in sys.argv[1:]
    source = read(SOURCE)
    stale = []
    for name, assistant in TARGETS.items():
        path = ROOT / name
        content = expected(assistant, source)
        if check:
            if not path.is_file() or read(path) != content:
                stale.append(name)
        else:
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_text(content, encoding="utf-8", newline="\n")
            print(f"wrote {name}")
    if stale:
        print(
            "Out of date: " + ", ".join(stale) + ". Run: python scripts/sync_agent_docs.py",
            file=sys.stderr,
        )
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
