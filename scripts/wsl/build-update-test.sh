#!/usr/bin/env bash
# Two signed test versions for the update test in the Windows Sandbox
# (scripts/sandbox/update-test.ps1): OLD and NEW installers, their update
# manifests and a GitHub-style releases list, all pointing at a small server
# inside the sandbox (http://127.0.0.1:8765).
#
# Test builds let the updater use plain http (dangerousInsecureTransportProtocol;
# the signature is still checked). They are written to the sandbox folder,
# never into dist\.
#
# Usage (from Windows):
#   wsl -d Ubuntu-aarui -u root -- bash /mnt/b/Github_my/aar_ui/scripts/wsl/build-update-test.sh [OLD] [NEW]
set -euo pipefail
source "$HOME/.cargo/env"

SRC="${AAR_UI_SRC:-/mnt/b/Github_my/aar_ui}"
WORK="$HOME/build/aar_ui"
TARGET=x86_64-pc-windows-msvc
OLD="${1:-0.1.90}"
NEW="${2:-0.1.91}"
OUT="${AAR_UPDATE_TEST_OUT:-/mnt/e/Windows_Sandbox/update-test/pkgs}"
PORT=8765
KEY=/root/.tauri/aar-desktop.key
[[ -f $KEY ]] || { echo "no signing key ($KEY)"; exit 1; }
export TAURI_SIGNING_PRIVATE_KEY="$(cat "$KEY")" TAURI_SIGNING_PRIVATE_KEY_PASSWORD=""

echo "==> sync $SRC -> $WORK"
mkdir -p "$WORK"
rsync -a --delete \
  --exclude node_modules --exclude dist --exclude dist-web \
  --exclude src-tauri/target --exclude src-tauri/gen --exclude .git --exclude dist-py \
  "$SRC/" "$WORK/"
cd "$WORK"
npm ci --no-audit --no-fund
[[ -f dist-py/python/python.exe ]] || WORK="$WORK" bash "$SRC/scripts/wsl/bundle-python.sh"

mkdir -p "$OUT"
rm -f "$OUT"/*
CONF=$(mktemp --suffix=.json)
for V in "$OLD" "$NEW"; do
  echo "==> test build $V"
  printf '{"version":"%s","plugins":{"updater":{"dangerousInsecureTransportProtocol":true}}}\n' "$V" > "$CONF"
  npx tauri build --runner cargo-xwin --target "$TARGET" --bundles nsis --config "$CONF"
  cp "src-tauri/target/$TARGET/release/bundle/nsis/Aar_${V}_x64-setup.exe" \
     "src-tauri/target/$TARGET/release/bundle/nsis/Aar_${V}_x64-setup.exe.sig" "$OUT/"
done
rm -f "$CONF"
cp src-tauri/Cargo.lock "$SRC/src-tauri/"

python3 - "$OUT" "$OLD" "$NEW" "$PORT" <<'PY'
import json, pathlib, sys
out, old, new, port = pathlib.Path(sys.argv[1]), sys.argv[2], sys.argv[3], sys.argv[4]
base = f"http://127.0.0.1:{port}/"
def manifest(v):
    sig = (out / f"Aar_{v}_x64-setup.exe.sig").read_text().strip()
    entry = {"signature": sig, "url": base + f"Aar_{v}_x64-setup.exe"}
    return {"version": v, "notes": f"test {v}", "pub_date": "2026-11-30T00:00:00Z",
            "platforms": {"windows-x86_64": entry, "windows-x86_64-nsis": entry}}
for v in (old, new):
    (out / f"latest-{v}.json").write_text(json.dumps(manifest(v), indent=2))
(out / "latest.json").write_text(json.dumps(manifest(new), indent=2))
releases = [{"tag_name": f"v{v}", "draft": False, "prerelease": False,
             "assets": [{"name": "latest.json", "browser_download_url": base + f"latest-{v}.json"}]} for v in (new, old)]
(out / "releases.json").write_text(json.dumps(releases, indent=2))
print("==> manifests:", ", ".join(p.name for p in sorted(out.glob("*.json"))))
PY
ls -la "$OUT"
