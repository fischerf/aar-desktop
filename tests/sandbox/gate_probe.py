"""The desktop server's gate on real Windows, no LLM (bundled runtime, in the sandbox).

  python.exe gate_probe.py <out_dir>

Starts the bundled Windows MCP server with ``WINDOWS_MCP_GATE`` like the widget
does and rewrites the gate file like the user's switch: off (no file, then
"enabled": false), on without the browser, on with the browser, off again.
Every step is logged to <out_dir>/log.txt and <out_dir>/gate_probe.json; the
exit code is the number of failed checks.
"""

from __future__ import annotations

import asyncio
import json
import os
import re
import subprocess
import sys
import tempfile
import time
from pathlib import Path

OUT = Path(sys.argv[1])
OFF, BROWSER, URLS = "OFF-MARK", "BROWSER-MARK", "URLS-MARK"
MESSAGES = {"off": f"switched off {OFF}", "browser": f"no browser {BROWSER}", "urls": f"no web {URLS}"}
BROWSERS = {"msedge": "browser", "chrome": "browser"}


def log(msg: str) -> None:
    line = f"{time.strftime('%H:%M:%S')} [gate] {msg}"
    print(line, flush=True)
    with open(OUT / "log.txt", "a", encoding="utf-8") as f:
        f.write(line + "\n")


async def main() -> int:
    from mcp import ClientSession, StdioServerParameters
    from mcp.client.stdio import stdio_client

    gate = Path(tempfile.mkdtemp(prefix="aar-gate-")) / "gate.json"
    # The SDK passes only a few variables on: hand over all of them plus the gate.
    env = {**os.environ, "WINDOWS_MCP_GATE": str(gate), "PYTHONUTF8": "1"}
    params = StdioServerParameters(command=sys.executable, args=["-m", "windows_mcp.server"], env=env)
    results: list[dict] = []

    def write(enabled: bool, browser: bool) -> None:
        data = {
            "enabled": enabled,
            "blocked": {} if browser else BROWSERS,
            "blockUrls": not browser,
            "messages": MESSAGES,
        }
        gate.write_text(json.dumps(data), encoding="utf-8")

    async with stdio_client(params) as (read, write_stream), ClientSession(read, write_stream) as s:
        await s.initialize()

        async def call(tool: str, **args) -> tuple[bool, str]:
            res = await s.call_tool(tool, args)
            return bool(res.isError), "\n".join(getattr(c, "text", "") for c in res.content)

        def check(name: str, ok: bool, detail: str = "") -> None:
            results.append({"check": name, "ok": bool(ok), "detail": detail[:300]})
            log(f"{'PASS' if ok else 'FAIL'}  {name}" + ("" if ok else f"  <- {detail[:300]!r}"))

        # 1. No file yet / switched off: every kind of tool refuses.
        err, text = await call("list_windows")
        check("no gate file: refused", err and "switched off" in text.lower(), text)
        write(False, False)
        for tool, args in (("list_windows", {}), ("launch_app", {"name_or_path": "charmap"}), ("screenshot", {})):
            err, text = await call(tool, **args)
            check(f"off: {tool} refused with the host's message", err and OFF in text, text)

        # 2. Switched on, the browser stays off limits.
        write(True, False)
        err, text = await call("list_windows")
        check("on: list_windows works", not err, text)
        err, text = await call("launch_app", name_or_path="charmap")
        check("on: an ordinary program starts", not err and "charmap" in text.lower(), text)
        err, text = await call("launch_app", name_or_path="msedge")
        check("on: launching the browser is refused", err and BROWSER in text, text)
        err, text = await call("launch_app", name_or_path="https://example.org")
        check("on: opening a web address is refused", err and URLS in text, text)
        # The user has their browser open (started outside the server).
        subprocess.Popen(["cmd", "/c", "start", "msedge", "about:blank"])
        edge = ""
        for _ in range(30):
            await asyncio.sleep(1)
            write(True, True)
            _, listing = await call("list_windows")
            write(True, False)
            edge = next((ln for ln in listing.splitlines() if "msedge" in ln.lower()), "")
            if edge:
                break
        check("the user's Edge window exists", bool(edge), edge)
        handle = (re.match(r"\s*(\d+)", edge) or [None, "0"])[1]
        err, text = await call("list_windows")
        check("on: browser windows are not listed", not err and "msedge" not in text.lower() and "not listed" in text, text)
        for tool, args in (
            ("focus_window", {}),
            ("get_ui_tree", {}),
            ("read_text", {}),
            ("screenshot", {}),
            ("send_keys", {"keys": "{Esc}"}),
            ("click_at", {"x": 0.5, "y": 0.5}),
        ):
            err, text = await call(tool, window=handle, **args)
            check(f"on: {tool} on the browser window is refused", err and BROWSER in text, text)
        err, text = await call("screenshot")
        check("on: no screenshot of the whole screen while the browser shows", err and "whole screen" in text, text)

        # 3. The user allows the browser too.
        write(True, True)
        err, text = await call("list_windows")
        check("browser allowed: its window is listed", not err and "msedge" in text.lower(), text)
        err, text = await call("focus_window", window=handle)
        check("browser allowed: focus_window works", not err, text)
        err, text = await call("get_ui_tree", window=handle, max_nodes=20)
        check("browser allowed: get_ui_tree works", not err, text)

        # 4. Off again: at once, in the running server.
        write(False, False)
        err, text = await call("get_ui_tree", window=handle)
        check("off again: refused at the next call", err and OFF in text, text)
        gate.unlink()
        err, text = await call("list_windows")
        check("gate file gone: refused", err and "switched off" in text.lower(), text)

    for proc in ("msedge.exe", "charmap.exe"):
        subprocess.run(["taskkill", "/F", "/IM", proc], capture_output=True)
    failed = [r for r in results if not r["ok"]]
    (OUT / "gate_probe.json").write_text(json.dumps(results, indent=2), encoding="utf-8")
    log(f"gate probe: {len(results) - len(failed)}/{len(results)} checks passed")
    return len(failed)


if __name__ == "__main__":
    sys.exit(asyncio.run(main()))
