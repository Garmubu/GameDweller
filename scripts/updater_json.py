"""Keeps only the NSIS setup in the update manifest (latest.json).

GameDweller publishes a single installer since 0.2.0. Without this step, the manifest also
lists the setup under the generic `windows-x86_64` key, which the updater of an installation
made with the MSI package of 0.1.0 falls back to: it would run the setup next to the MSI
installation. Those installations get no update and are told to reinstall with the setup.

Usage: python scripts/updater_json.py latest.json
"""

import json
import sys

NSIS = "windows-x86_64-nsis"


def main(path: str) -> int:
    with open(path, encoding="utf-8") as file:
        manifest = json.load(file)
    platforms = manifest.get("platforms", {})
    setup = platforms.get(NSIS)
    if not setup or not setup.get("url", "").endswith("-setup.exe") or not setup.get("signature"):
        print(f"{NSIS} is missing or does not point to a signed setup: {setup}", file=sys.stderr)
        return 1
    manifest["platforms"] = {NSIS: setup}
    with open(path, "w", encoding="utf-8", newline="\n") as file:
        json.dump(manifest, file, indent=2)
        file.write("\n")
    print(f"latest.json: {NSIS} -> {setup['url']}")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1]))
