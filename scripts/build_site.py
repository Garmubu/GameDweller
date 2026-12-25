"""Builds the page of the project (GitHub Pages) from `site/`.

    python scripts/build_site.py _site [--base URL] [--release release.json]

The page exists in the five languages of the application: English at the root, the others in
their own folder. The texts are in `site/i18n/<language>.json`; `{{app:key}}` takes a text of the
application itself. `--release` is the answer of the GitHub API for the latest release: without
it, the page links to the releases and shows the version of `package.json`.

Fails on a missing or unused text, a language that lacks a key, or a missing file.
"""

from __future__ import annotations

import argparse
import html
import json
import re
import shutil
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
SITE = ROOT / "site"
REPO = "https://github.com/Garmubu/GameDweller"
BASE = "https://garmubu.github.io/GameDweller/"
LANGUAGES = {
    "en": "English",
    "fr": "Français",
    "es": "Español",
    "it": "Italiano",
    "de": "Deutsch",
}
SETUP = "_x64-setup.exe"

# On the root page, follows the language of the browser once, unless a language was chosen.
REDIRECT = """<script>
try {
  const choice = sessionStorage.getItem('language');
  const wanted = (navigator.language || '').slice(0, 2);
  if (!choice && %s.includes(wanted)) location.replace(wanted + '/');
} catch { /* no storage: the page stays in English */ }
</script>"""
# Remembers that a page was shown: "English" can then be chosen from another language.
CHOICE = """<script>
try { sessionStorage.setItem('language', document.documentElement.lang); } catch { /* no storage */ }
</script>"""


def flat(texts: dict, prefix: str = "") -> dict[str, str]:
    found: dict[str, str] = {}
    for key, value in texts.items():
        if isinstance(value, dict):
            found |= flat(value, f"{prefix}{key}.")
        else:
            found[prefix + key] = value
    return found


def load(path: Path) -> dict[str, str]:
    return flat(json.loads(path.read_text(encoding="utf-8")))


def release(path: Path | None) -> dict:
    """Version, address and size (MB) of the setup."""
    version = json.loads((ROOT / "package.json").read_text(encoding="utf-8"))["version"]
    if path is None:
        return {"version": version, "url": f"{REPO}/releases/latest", "size": 12}
    latest = json.loads(path.read_text(encoding="utf-8"))
    for asset in latest["assets"]:
        if asset["name"].endswith(SETUP):
            return {
                "version": latest["tag_name"].removeprefix("v"),
                "url": asset["browser_download_url"],
                "size": round(asset["size"] / 1_000_000),
            }
    raise SystemExit(f"::error::no {SETUP} in the release {latest['tag_name']}")


def page_path(language: str) -> str:
    return "" if language == "en" else f"{language}/"


def markup(language: str, base: str) -> dict[str, str]:
    """Parts of the page that are HTML, written as they are."""
    root = "" if language == "en" else "../"
    links = []
    for code, name in LANGUAGES.items():
        current = ' aria-current="page"' if code == language else ""
        links.append(
            f'<a href="{root}{page_path(code) or "./"}" lang="{code}" hreflang="{code}"{current}>{name}</a>'
        )
    alternates = [
        f'<link rel="alternate" hreflang="{code}" href="{base}{page_path(code)}">'
        for code in LANGUAGES
    ]
    others = json.dumps([code for code in LANGUAGES if code != "en"])
    return {
        "page.languages": "\n".join(links),
        "page.alternates": "\n".join(alternates),
        "page.redirect": (REDIRECT % others if language == "en" else "") + CHOICE,
        "page.path": page_path(language) or "./",
        "page.url": base + page_path(language),
        "page.base": base,
        "root": root,
        "lang": language,
        "repo": REPO,
    }


def render(template: str, language: str, base: str, setup: dict) -> str:
    texts = load(SITE / "i18n" / f"{language}.json")
    application = load(ROOT / "src" / "lib" / "i18n" / f"{language}.json")
    ready = markup(language, base) | {"release.url": html.escape(setup["url"])}
    used: set[str] = set()

    def value(match: re.Match[str]) -> str:
        key = match.group(1)
        if key in ready:
            return ready[key]
        if key.startswith("app:"):
            return html.escape(application[key.removeprefix("app:")])
        used.add(key)
        text = texts[key].replace("{version}", setup["version"]).replace("{size}", str(setup["size"]))
        return html.escape(text)

    page = re.sub(r"\{\{([^}]+)\}\}", value, template)
    if unused := set(texts) - used:
        raise SystemExit(f"::error::{language}: texts never shown: {sorted(unused)}")
    return page


def check_files(page: str, folder: Path, base: str, output: Path) -> None:
    for link in re.findall(r'(?:src|href|content)="([^"#]+)"', page):
        if link.startswith(base):
            target = output / link.removeprefix(base)
        elif ":" in link or not link.startswith(("./", "../", "assets/", "style.css", *LANGUAGES)):
            continue
        else:
            target = folder / link
        if not (target / "index.html" if target.is_dir() else target).is_file():
            raise SystemExit(f"::error::missing file: {link} (from {folder})")


def main() -> None:
    parser = argparse.ArgumentParser(description="Builds the page of the project.")
    parser.add_argument("output", type=Path)
    parser.add_argument("--base", default=BASE, help="address of the site")
    parser.add_argument("--release", type=Path, help="latest release, as given by the GitHub API")
    options = parser.parse_args()
    base = options.base.rstrip("/") + "/"
    setup = release(options.release)
    template = (SITE / "template.html").read_text(encoding="utf-8")

    if options.output.exists():
        shutil.rmtree(options.output)
    shutil.copytree(SITE / "assets", options.output / "assets")
    shutil.copy(SITE / "style.css", options.output)
    shutil.copy(ROOT / "src-tauri" / "icons" / "128x128@2x.png", options.output / "assets" / "icon.png")
    pages = {}
    for language in LANGUAGES:
        try:
            pages[language] = render(template, language, base, setup)
        except KeyError as key:
            raise SystemExit(f"::error::{language}: missing text {key}") from None
        folder = options.output / page_path(language)
        folder.mkdir(exist_ok=True)
        (folder / "index.html").write_text(pages[language], encoding="utf-8", newline="\n")
    for language, page in pages.items():
        check_files(page, options.output / page_path(language), base, options.output)
    print(f"{len(pages)} pages for version {setup['version']} in {options.output}")


if __name__ == "__main__":
    sys.exit(main())
