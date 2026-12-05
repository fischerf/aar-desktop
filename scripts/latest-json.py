#!/usr/bin/env python3
"""Write dist/latest.json, the update manifest attached to every GitHub release.

The widget reads it (src-tauri/src/updates.rs): the newest one through
`releases/latest/download/latest.json`, older ones for "Install previous
version". It takes the signatures (`<package>.sig`) the build leaves next to
the packages, so run it after build.sh and/or build-linux.sh – both scripts
call it; packages without a signature are left out (with a warning).

Usage: latest-json.py <dist dir> <version>
"""

import datetime
import json
import pathlib
import re
import sys

REPO = "https://github.com/fischerf/aar-desktop"


def notes(dist: pathlib.Path, version: str) -> str:
    """First paragraph of the release notes, without Markdown emphasis."""
    path = dist / f"release-notes-{version}.md"
    if not path.is_file():
        return ""
    first = path.read_text(encoding="utf-8").strip().split("\n\n", 1)[0]
    return re.sub(r"\*\*|__|`", "", " ".join(first.split()))


def main() -> int:
    dist, version = pathlib.Path(sys.argv[1]), sys.argv[2]
    base = f"{REPO}/releases/download/v{version}/"
    # Manifest keys: `<os>-<arch>-<bundle>` first, then `<os>-<arch>` (tauri-plugin-updater).
    # Only the AppImage replaces itself on Linux; rpm users get the release page.
    packages = [
        (("windows-x86_64", "windows-x86_64-nsis"), dist / f"Aar_{version}_x64-setup.exe"),
        (("linux-x86_64", "linux-x86_64-appimage"), dist / "linux" / f"Aar_{version}_amd64.AppImage"),
        (("linux-x86_64-rpm",), dist / "linux" / f"Aar-{version}-1.x86_64.rpm"),
    ]
    platforms, missing = {}, []
    for keys, package in packages:
        sig = package.with_name(package.name + ".sig")
        if not (package.is_file() and sig.is_file()):
            missing.append(package.name)
            continue
        for key in keys:
            platforms[key] = {"signature": sig.read_text(encoding="utf-8").strip(), "url": base + package.name}
    manifest = {
        "version": version,
        "notes": notes(dist, version),
        "pub_date": datetime.datetime.now(datetime.timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ"),
        "platforms": platforms,
    }
    out = dist / "latest.json"
    with open(out, "w", encoding="utf-8", newline="\n") as f:
        json.dump(manifest, f, indent=2, ensure_ascii=False)
        f.write("\n")
    print(f"==> {out}: {', '.join(platforms) or 'no signed packages'}")
    if missing:
        print(f"    WARNING: not signed / not built yet: {', '.join(missing)}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
