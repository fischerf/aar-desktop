"""Load of one graphics card (Windows performance counters, any vendor).

The photo indexer asks between two photos whether something else – a chat
through another program, a game, a video export – is using the card the vision
model runs on. Task Manager reads the same counters.
"""

from __future__ import annotations

import ctypes
import os
import re
import time

MIN_WINDOW = 0.5  # seconds between two samples; shorter windows are too jumpy

_INSTANCE = re.compile(r"_luid_(0x[0-9a-f]+_0x[0-9a-f]+)_phys_\d+_eng_(\d+)_engtype_(.*)$", re.IGNORECASE)
# Language models, games and rendering; not video playback or memory copies.
_ENGINES = ("3d", "compute", "cuda", "high priority compute")


def engine_load(samples: list[tuple[str, float]], luid: str) -> float:
    """Percent of the busiest 3D/compute engine of the card *luid*. *samples* are
    the counter's instances: one per process and engine, so they are added up."""
    engines: dict[str, float] = {}
    for name, value in samples:
        m = _INSTANCE.search(name)
        if m and m.group(1).lower() == luid.lower() and m.group(3).lower().startswith(_ENGINES):
            engines[m.group(2)] = engines.get(m.group(2), 0.0) + value
    return min(100.0, max(engines.values(), default=0.0))


class GpuLoad:
    """Average load since the last `mark()` (or the last `percent()`)."""

    def __init__(self, luid: str) -> None:
        self.luid = luid
        self._pdh = ctypes.WinDLL("pdh")
        self._query = ctypes.c_void_p()
        self._counter = ctypes.c_void_p()
        self._check(self._pdh.PdhOpenQueryW(None, None, ctypes.byref(self._query)))
        self._check(
            self._pdh.PdhAddEnglishCounterW(
                self._query, r"\GPU Engine(*)\Utilization Percentage", None, ctypes.byref(self._counter)
            )
        )
        self._at = 0.0
        self.mark()

    @staticmethod
    def _check(status: int) -> None:
        if status & 0xFFFFFFFF:
            raise OSError(f"PDH 0x{status & 0xFFFFFFFF:08x}")

    def mark(self) -> None:
        """Start a new window here (our own request to the model just ended)."""
        self._check(self._pdh.PdhCollectQueryData(self._query))
        self._at = time.monotonic()

    def percent(self) -> float:
        time.sleep(max(0.0, MIN_WINDOW - (time.monotonic() - self._at)))
        self.mark()
        return engine_load(self._samples(), self.luid)

    def _samples(self) -> list[tuple[str, float]]:
        class Value(ctypes.Structure):
            _fields_ = [("status", ctypes.c_ulong), ("value", ctypes.c_double)]

        class Item(ctypes.Structure):
            _fields_ = [("name", ctypes.c_wchar_p), ("value", Value)]

        fmt_double, more_data = 0x200, 0x800007D2
        size, count = ctypes.c_ulong(0), ctypes.c_ulong(0)
        args = (self._counter, fmt_double, ctypes.byref(size), ctypes.byref(count))
        if self._pdh.PdhGetFormattedCounterArrayW(*args, None) & 0xFFFFFFFF != more_data:
            return []
        buf = ctypes.create_string_buffer(size.value)
        if self._pdh.PdhGetFormattedCounterArrayW(*args, buf):
            return []  # a process ended in between: next time
        items = ctypes.cast(buf, ctypes.POINTER(Item))
        return [(items[i].name, items[i].value.value) for i in range(count.value) if items[i].value.status in (0, 1)]


def open_load(luid: str) -> GpuLoad | None:
    """Load meter for the card, or None (no card given, not Windows, no counters)."""
    if not luid or os.name != "nt":
        return None
    try:
        return GpuLoad(luid)
    except (OSError, AttributeError):
        return None
