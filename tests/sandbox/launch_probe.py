"""Programs started by launch_app must outlive the desktop server (MCP job object).

python launch_probe.py <out_dir>: start Edge (URL) and cmd through the MCP server,
stop the server, check the windows are still there.
"""
import asyncio
import subprocess
import sys
import time
from pathlib import Path

OUT = Path(sys.argv[1])
OUT.mkdir(parents=True, exist_ok=True)


def log(m):
    line = f"{time.strftime('%H:%M:%S')} {m}"
    print(line, flush=True)
    with open(OUT / "launch_probe.txt", "a", encoding="utf-8") as f:
        f.write(line + "\n")


async def main():
    from mcp import ClientSession, StdioServerParameters
    from mcp.client.stdio import stdio_client
    from windows_mcp import uia

    for exe in ("msedge.exe", "cmd.exe"):
        subprocess.run(["taskkill", "/F", "/IM", exe], capture_output=True)
    params = StdioServerParameters(command=sys.executable, args=["-m", "windows_mcp.server"])
    async with stdio_client(params) as (r, w), ClientSession(r, w) as s:
        await s.initialize()
        for name, args in (("msedge", "https://example.com"), ("cmd", "/k echo aar")):
            res = await s.call_tool("launch_app", {"name_or_path": name, "args": args, "wait_seconds": 15})
            log(f"launch {name}: {' '.join(getattr(c, 'text', '') for c in res.content)}")
    log("server stopped")
    time.sleep(3)
    left = [w.line() for w in uia.list_windows() if w.process.lower() in ("msedge.exe", "cmd.exe")]
    log("still open: " + "; ".join(left))
    ok = any("msedge" in x for x in left) and any("cmd.exe" in x for x in left)
    log("PASS programs outlive the server" if ok else "FAIL programs closed with the server")


asyncio.run(main())
