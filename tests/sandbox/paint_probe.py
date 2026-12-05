"""Paint experiment inside Windows Sandbox (run with the bundled runtime).

  python.exe paint_probe.py <probe|script> <out_dir>

probe : start Paint, dump its UI tree with screen rectangles, try a mouse drag
script: draw a sunset through the MCP server's tools, no LLM (proves the tools suffice)
The LLM version of the task is "paint" in desktop_tasks.py.
"""

from __future__ import annotations

import json
import sys
import time
from pathlib import Path

MODE, OUT = sys.argv[1], Path(sys.argv[2])


def log(msg: str) -> None:
    line = f"{time.strftime('%H:%M:%S')} {msg}"
    print(line, flush=True)
    with open(OUT / "log.txt", "a", encoding="utf-8") as f:
        f.write(line + "\n")


def save_shot(name: str, hwnd: int | None = None) -> None:
    from windows_mcp import uia

    png, w, h = uia.screenshot(hwnd, 1600)
    (OUT / name).write_bytes(png)
    log(f"screenshot {name} {w}x{h}")


def dump_rects(hwnd: int, path: Path) -> None:
    """Every element with type, name, automation id and screen rectangle."""
    import uiautomation as auto

    root = auto.ControlFromHandle(hwnd)
    lines: list[str] = []

    def walk(c, depth: int) -> None:
        if len(lines) > 3000 or depth > 40:
            return
        try:
            r = c.BoundingRectangle
            lines.append(
                f"{'  ' * depth}{c.ControlTypeName} \"{c.Name}\" #{c.AutomationId} "
                f"cls={c.ClassName} rect=({r.left},{r.top},{r.right},{r.bottom})"
            )
            for ch in c.GetChildren():
                walk(ch, depth + 1)
        except Exception as e:  # noqa: BLE001
            lines.append(f"{'  ' * depth}! {e}")

    walk(root, 0)
    path.write_text("\n".join(lines), encoding="utf-8")
    log(f"rects: {len(lines)} elements -> {path.name}")


def _find(hwnd: int, words: tuple[str, ...]):
    """First button-like control whose name contains one of *words*."""
    import uiautomation as auto

    def walk(c, depth: int):
        if depth > 30:
            return None
        for ch in c.GetChildren():
            try:
                name = (ch.Name or "").lower()
                if ch.ControlTypeName in ("ButtonControl", "SplitButtonControl",
                                          "ComboBoxControl", "MenuItemControl") and any(
                        w in name for w in words):
                    return ch
            except Exception:  # noqa: BLE001
                continue
            found = walk(ch, depth + 1)
            if found is not None:
                return found
        return None

    return walk(auto.ControlFromHandle(hwnd), 0)


def start_paint() -> int:
    from windows_mcp import uia

    log("launch: " + uia.launch("Paint", "", 30).replace("\n", " | "))
    time.sleep(3)
    for w in uia.list_windows():
        if "paint" in (w.process or "").lower() or "paint" in w.title.lower():
            log(f"paint window {w.line()}")
            return w.handle
    raise SystemExit("no Paint window")


def probe() -> int:
    import ctypes

    import uiautomation as auto
    from windows_mcp import uia

    ctypes.windll.user32.SetProcessDPIAware()
    log(f"screen {ctypes.windll.user32.GetSystemMetrics(0)}x{ctypes.windll.user32.GetSystemMetrics(1)}")
    hwnd = start_paint()
    uia.focus(hwnd)
    time.sleep(1)
    save_shot("paint-start.png")
    (OUT / "tree.txt").write_text(uia.ui_tree(hwnd, 30, 800), encoding="utf-8")
    dump_rects(hwnd, OUT / "rects.txt")
    # Controls a Paint helper needs: colour dialog, shape fill, zoom to fit.
    for i, words in enumerate((("bearbeiten", "edit color"), ("füllung", "fill"),
                               ("anpassen", "fit"))):
        ctl = _find(hwnd, words)
        if ctl is None:
            log(f"probe {words}: not found")
            continue
        log(f"probe {words}: {ctl.ControlTypeName} {ctl.Name!r} #{ctl.AutomationId}")
        try:
            uia.click(hwnd, f"automation_id={ctl.AutomationId}" if ctl.AutomationId
                      else f"name={ctl.Name}")
        except Exception as e:  # noqa: BLE001
            log(f"  click failed: {e}")
        time.sleep(1.5)
        save_shot(f"probe-{i}.png")
        for w in uia.list_windows():
            log(f"  window {w.line()}")
            if w.handle != hwnd and "paint" in (w.process or "").lower():
                dump_rects(w.handle, OUT / f"probe-{i}-window.txt")
        dump_rects(hwnd, OUT / f"probe-{i}-rects.txt")
        auto.SendKeys("{Esc}", interval=0.05)
        time.sleep(0.8)
    # Raw drag in the window centre with whatever tool is active.
    r = auto.ControlFromHandle(hwnd).BoundingRectangle
    cx, cy = r.xcenter(), r.ycenter()
    auto.PressMouse(cx - 100, cy)
    for i in range(1, 21):
        auto.MoveTo(cx - 100 + i * 10, cy + (i % 5) * 8, moveSpeed=0, waitTime=0.01)
    auto.ReleaseMouse(waitTime=0.2)
    time.sleep(0.5)
    save_shot("paint-drag.png")
    return 0


# Sunset from Paint's own tools: fill bands separated by lines, an oval sun on the
# horizon, brush strokes on the sea. Canvas positions are fractions (0..1).
W_SUN = 120 / 2448  # sun radius 120 px; the default canvas is 2448x1012 px in the sandbox
H_SUN = 120 / 1012
RECIPE: list[tuple[str, dict]] = [
    ("click_element", {"element": "type=Button;name=Füllen"}),
    ("click_element", {"element": "type=ListItem;name=Lila"}),
    ("click_at", {"element": "automation_id=image", "x": 0.5, "y": 0.5}),
    ("shot", {"name": "step1-fill.png"}),
    ("click_element", {"element": "type=Button;name=Linie"}),
    ("click_element", {"element": "type=ListItem;name=Rot"}),
    ("drag", {"element": "automation_id=image", "points": [[0, 0.15], [1, 0.15]]}),
    ("click_element", {"element": "type=Button;name=Linie"}),
    ("click_element", {"element": "type=ListItem;name=Orange"}),
    ("drag", {"element": "automation_id=image", "points": [[0, 0.3], [1, 0.3]]}),
    ("click_element", {"element": "type=Button;name=Linie"}),
    ("click_element", {"element": "type=ListItem;name=Gold"}),
    ("drag", {"element": "automation_id=image", "points": [[0, 0.45], [1, 0.45]]}),
    ("click_element", {"element": "type=Button;name=Linie"}),
    ("click_element", {"element": "type=ListItem;name=Indigoblau"}),
    ("drag", {"element": "automation_id=image", "points": [[0, 0.6], [1, 0.6]]}),
    ("click_element", {"element": "type=Button;name=Oval"}),
    ("click_element", {"element": "type=ListItem;name=Gelb"}),
    ("drag", {"element": "automation_id=image",
              "points": [[0.5 - W_SUN, 0.6 - H_SUN], [0.5 + W_SUN, 0.6 + H_SUN]]}),
    ("shot", {"name": "step2-lines.png"}),
    ("click_element", {"element": "type=Button;name=Füllen"}),
    ("click_element", {"element": "type=ListItem;name=Rot"}),
    ("click_at", {"element": "automation_id=image", "x": 0.1, "y": 0.22}),
    ("click_element", {"element": "type=ListItem;name=Orange"}),
    ("click_at", {"element": "automation_id=image", "x": 0.1, "y": 0.37}),
    ("click_element", {"element": "type=ListItem;name=Gold"}),
    ("click_at", {"element": "automation_id=image", "x": 0.1, "y": 0.52}),
    ("click_element", {"element": "type=ListItem;name=Indigoblau"}),
    ("click_at", {"element": "automation_id=image", "x": 0.1, "y": 0.8}),
    ("click_element", {"element": "type=ListItem;name=Gelb"}),
    ("click_at", {"element": "automation_id=image", "x": 0.5, "y": 0.55}),
    ("click_element", {"element": "type=ListItem;name=Orange"}),
    ("click_at", {"element": "automation_id=image", "x": 0.5, "y": 0.66}),
    ("click_element", {"element": "automation_id=BrushesSplitButton"}),
    ("click_element", {"element": "type=ListItem;name=Helltürkis"}),
    *[
        ("drag", {"element": "automation_id=image",
                  "points": [[x + i * 0.02, y + (0.008 if i % 2 else 0)] for i in range(6)]})
        for x, y in ((0.15, 0.7), (0.3, 0.82), (0.65, 0.75), (0.78, 0.9), (0.4, 0.93))
    ],
    ("shot", {"name": "step3-done.png"}),
]


async def scripted() -> int:
    from mcp import ClientSession, StdioServerParameters
    from mcp.client.stdio import stdio_client

    params = StdioServerParameters(command=sys.executable, args=["-m", "windows_mcp.server"])
    failures = 0
    async with stdio_client(params) as (read, write), ClientSession(read, write) as s:
        await s.initialize()
        tools = [t.name for t in (await s.list_tools()).tools]
        log(f"tools: {', '.join(tools)}")
        res = await s.call_tool("launch_app", {"name_or_path": "Paint", "wait_seconds": 30})
        log("launch_app: " + res.content[0].text.replace("\n", " | "))
        await s.call_tool("focus_window", {"window": "Paint"})
        for tool, args in RECIPE:
            if tool == "shot":
                res = await s.call_tool("screenshot", {"window": "Paint", "max_width": 1600})
                import base64

                (OUT / args["name"]).write_bytes(base64.b64decode(res.content[0].data))
                log(f"shot {args['name']}")
                continue
            res = await s.call_tool(tool, {"window": "Paint", **args})
            text = " ".join(getattr(c, "text", "") for c in res.content).replace("\n", " | ")
            failures += bool(res.isError)
            log(f"{'ERR' if res.isError else 'ok '} {tool} {json.dumps(args, ensure_ascii=False)[:90]} -> {text[:160]}")
    log(f"scripted sunset: {failures} failed calls")
    return 1 if failures else 0


# The same sunset through paint_draw: one call, Paint's tools do the rest.
SUNSET = [
    {"shape": "rectangle", "from": [0, 0], "to": [1, 0.16], "color": "#2B1B5A"},
    {"shape": "rectangle", "from": [0, 0.16], "to": [1, 0.3], "color": "#6B2D7B"},
    {"shape": "rectangle", "from": [0, 0.3], "to": [1, 0.42], "color": "#C8475E"},
    {"shape": "rectangle", "from": [0, 0.42], "to": [1, 0.52], "color": "#F28C3A"},
    {"shape": "rectangle", "from": [0, 0.52], "to": [1, 0.62], "color": "#FFC857"},
    {"shape": "circle", "center": [0.5, 0.62], "radius": 0.16, "color": "#FFE36E"},
    {"shape": "rectangle", "from": [0, 0.62], "to": [1, 1], "color": "#1D3E6E"},
    {"shape": "brush", "points": [[0.42, 0.68], [0.58, 0.68]], "color": "#FFC857"},
    {"shape": "brush", "points": [[0.38, 0.74], [0.62, 0.74]], "color": "#F28C3A"},
    {"shape": "brush", "points": [[0.44, 0.8], [0.56, 0.8]], "color": "#FFC857"},
    {"shape": "line", "from": [0.1, 0.2], "to": [0.16, 0.24], "color": "black"},
    {"shape": "line", "from": [0.16, 0.24], "to": [0.22, 0.2], "color": "black"},
    {"shape": "triangle", "from": [0.72, 0.5], "to": [0.98, 0.62], "color": "#3B2A4A"},
]


async def draw() -> int:
    """paint_draw (+ color_map, element screenshot) through the MCP server, no LLM."""
    import base64

    from mcp import ClientSession, StdioServerParameters
    from mcp.client.stdio import stdio_client

    params = StdioServerParameters(command=sys.executable, args=["-m", "windows_mcp.server"])
    async with stdio_client(params) as (read, write), ClientSession(read, write) as s:
        await s.initialize()
        t0 = time.time()
        res = await s.call_tool("paint_draw", {"shapes": SUNSET})
        text = " ".join(getattr(c, "text", "") for c in res.content)
        log(f"paint_draw {'ERR' if res.isError else 'ok'} {time.time() - t0:.0f}s:\n{text}")
        res2 = await s.call_tool("color_map", {"window": "Paint", "element": "automation_id=image",
                                               "columns": 20, "rows": 10})
        log("color_map: " + " ".join(getattr(c, "text", "") for c in res2.content))
        res3 = await s.call_tool("screenshot", {"window": "Paint", "element": "automation_id=image"})
        for c in res3.content:
            if getattr(c, "data", None):
                (OUT / "draw-canvas.png").write_bytes(base64.b64decode(c.data))
            else:
                log("screenshot: " + c.text)
        save_shot("draw-window.png")
        return 1 if res.isError else 0


def cover() -> int:
    """What covers the canvas after choosing a colour, and what makes it go away."""
    import ctypes
    from ctypes import wintypes

    import uiautomation as auto
    from windows_mcp import paint as paint_mod
    from windows_mcp import uia

    user32 = ctypes.WinDLL("user32", use_last_error=True)
    user32.WindowFromPoint.argtypes = [wintypes.POINT]
    user32.WindowFromPoint.restype = wintypes.HWND
    user32.GetAncestor.argtypes = [wintypes.HWND, ctypes.c_uint]
    user32.GetAncestor.restype = wintypes.HWND
    user32.FindWindowW.restype = wintypes.HWND
    user32.SetWindowPos.argtypes = [wintypes.HWND, wintypes.HWND, ctypes.c_int, ctypes.c_int,
                                    ctypes.c_int, ctypes.c_int, ctypes.c_uint]

    def describe(h: int) -> str:
        cls = ctypes.create_unicode_buffer(256)
        user32.GetClassNameW(h, cls, 256)
        r = wintypes.RECT()
        user32.GetWindowRect(h, ctypes.byref(r))
        kids = []
        try:
            for c in auto.ControlFromHandle(h).GetChildren():
                kids.append(f"{c.ControlTypeName}:{c.Name!r}")
                kids += [f"  {g.ControlTypeName}:{g.Name!r}" for g in c.GetChildren()][:4]
        except Exception as e:  # noqa: BLE001
            kids.append(f"! {e}")
        return (f"hwnd={h} cls={cls.value} rect=({r.left},{r.top},{r.right},{r.bottom}) "
                f"visible={bool(user32.IsWindowVisible(h))} uia={kids[:8]}")

    def report(tag: str, hwnd: int, area: tuple[int, int, int, int]) -> bool:
        x0, y0, x1, y1 = area
        pts = [(x0 + (x1 - x0) * fx // 10, y0 + (y1 - y0) * fy // 10) for fx in (1, 5, 9) for fy in (1, 5, 9)]
        bad = {}
        for x, y in pts:
            h = user32.WindowFromPoint(wintypes.POINT(x, y))
            root = user32.GetAncestor(h, 2) if h else 0
            if root != hwnd:
                bad.setdefault(root, []).append((x, y))
        try:
            focus = auto.GetFocusedControl()
            f = f"{focus.ControlTypeName}:{focus.Name!r}"
        except Exception as e:  # noqa: BLE001
            f = f"? {e}"
        log(f"[{tag}] covered points: {sum(len(v) for v in bad.values())}/9 focus={f}")
        for root, p in bad.items():
            log(f"[{tag}]   by {describe(root)} at {p[:3]}")
        return not bad

    hwnd = start_paint()
    for _ in range(20):  # Paint builds its toolbar a moment after the window appears
        try:
            p = paint_mod.Paint(hwnd)
            break
        except Exception:  # noqa: BLE001
            time.sleep(1)
    else:
        p = paint_mod.Paint(hwnd)
    area = p.area()
    log(f"canvas area {area}")
    report("fresh", hwnd, area)
    p.set_color(0, (123, 45, 142))
    report("after set_color 1", hwnd, area)
    # A filled shape sets colour 2 and then selects colour 1 again (keyboard focus on it).
    p.set_color(1, (240, 140, 60))
    time.sleep(1.0)
    report("after set_color 2", hwnd, area)
    for w in uia.list_windows():
        if w.process.lower() == "mspaint.exe" and w.handle != hwnd:
            log(f"other paint window: {w.line()}")
    import subprocess

    # The widget run: Paint nearly full screen, the always-on-top Aar window bottom right
    # over the canvas. A topmost console window plays the Aar window here.
    user32.ShowWindow(hwnd, 3)  # SW_MAXIMIZE
    time.sleep(1.5)
    x0, y0, x1, y1 = p._fit()
    subprocess.Popen(["cmd", "/k", "title AarCoverTest"], creationflags=subprocess.CREATE_NEW_CONSOLE)
    blocker = 0
    for _ in range(20):
        time.sleep(0.5)
        blocker = (user32.FindWindowW(None, "AarCoverTest")
                   or user32.FindWindowW(None, "Administrator: AarCoverTest"))
        if blocker:
            break
    log(f"blocker window {blocker}")
    user32.SetWindowPos(blocker, -1, x1 - (x1 - x0) // 3, y0 + (y1 - y0) // 3,
                        (x1 - x0) // 3 + 40, (y1 - y0) * 2 // 3 + 40, 0x0040)  # HWND_TOPMOST, show
    time.sleep(1)
    report("blocker over canvas", hwnd, (x0, y0, x1, y1))
    save_shot("cover.png")
    from windows_mcp.core import parse_shapes
    try:
        left, top, right, bottom = p.area()
        log(f"area after: {(left, top, right, bottom)} moved={p.moved}")
        shape = parse_shapes([{"shape": "rectangle", "from": [0, 0], "to": [1, 0.45], "color": "#7b2d8e"}],
                             (right - left) / max(1, bottom - top))[0]
        p.draw(shape)
        p.commit()
        log(f"RESULT draw beside the blocker: ok (moved={p.moved})")
    except Exception as e:  # noqa: BLE001
        log(f"RESULT draw beside the blocker: {e}")
    save_shot("cover-drawn.png")
    return 0


def main() -> int:
    OUT.mkdir(parents=True, exist_ok=True)
    if MODE == "probe":
        return probe()
    if MODE == "cover":
        return cover()
    if MODE in ("script", "draw"):
        import asyncio

        return asyncio.run(scripted() if MODE == "script" else draw())
    raise SystemExit(f"mode {MODE} not implemented yet")


if __name__ == "__main__":
    sys.exit(main())
