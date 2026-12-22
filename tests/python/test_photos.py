"""Photo indexer against a fake model server (needs Pillow, no model, no GPU).

    PYTHONPATH=python python -m unittest discover -s tests/python
"""

from __future__ import annotations

import http.server
import json
import tempfile
import threading
import time
import unittest
from pathlib import Path
from unittest import mock

from PIL import Image

from aar_desktop import gpu
from aar_desktop import photos as P

ANSWER = {"description": "A wooden table.", "objects": ["table"], "people": 0, "scene": "indoor", "place": "kitchen", "text": ""}


class FakeServer(http.server.ThreadingHTTPServer):
    def __init__(self) -> None:
        super().__init__(("127.0.0.1", 0), Handler)
        self.requests: list[tuple[str, dict, dict]] = []
        self.vision = True
        self.strict = False
        self.delay = 0.0
        self.started = threading.Event()
        threading.Thread(target=self.serve_forever, daemon=True).start()

    @property
    def url(self) -> str:
        return f"http://127.0.0.1:{self.server_port}"

    def photos_asked(self) -> int:
        return sum("search index" in json.dumps(b) for _, b, _ in self.requests)


class Handler(http.server.BaseHTTPRequestHandler):
    server: FakeServer

    def do_POST(self) -> None:
        body = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        self.server.requests.append((self.path, body, dict(self.headers)))
        if self.path == "/api/show":
            return self.reply(200, {"capabilities": ["completion", "vision"] if self.server.vision else ["completion"]})
        if self.path == "/api/generate":
            return self.reply(200, {"done": True})
        if self.server.strict and "chat_template_kwargs" in body:
            return self.reply(400, {"error": "unknown field"})
        if not self.server.vision:
            return self.reply(500, {"error": "image input is not supported"})
        color = "Which color" in json.dumps(body)
        if not color:
            self.server.started.set()
            time.sleep(self.server.delay)
        text = "Purple." if color else f"<think>hm</think>\n```json\n{json.dumps(ANSWER)}\n```"
        message = {"role": "assistant", "content": text}
        self.reply(200, {"message": message} if self.path == "/api/chat" else {"choices": [{"message": message}]})

    def reply(self, status: int, data: dict) -> None:
        raw = json.dumps(data).encode()
        try:
            self.send_response(status)
            self.send_header("Content-Length", str(len(raw)))
            self.end_headers()
            self.wfile.write(raw)
        except OSError:
            pass  # the indexer hung up

    def log_message(self, *args: object) -> None:
        pass


class IndexTest(unittest.TestCase):
    def setUp(self) -> None:
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        root = Path(tmp.name)
        (root / "photos").mkdir()
        for i in range(3):
            Image.effect_noise((200, 150), 60).save(root / "photos" / f"{i}.jpg")
        self.server = FakeServer()
        self.addCleanup(self.server.server_close)
        self.addCleanup(self.server.shutdown)
        self.cfg = P.Config([root / "photos"], root / "db", self.server.url + "/v1/chat/completions", "m", "openai")
        self.cfg.db_dir.mkdir()
        poll = mock.patch.object(P, "POLL", 0.05)
        poll.start()
        self.addCleanup(poll.stop)

    def chat(self, seconds: float) -> None:
        self.cfg.chat_file.write_text(str(time.time() + seconds))

    def progress(self) -> dict:
        return P.read_progress(self.cfg)

    def test_openai_server(self) -> None:
        self.cfg.key = "secret"
        self.assertEqual(P.cmd_index(self.cfg), 0)
        hits, total = P.search(self.cfg, ["table"])
        self.assertEqual((total, hits[0]["description"]), (3, "A wooden table."))
        path, body, headers = self.server.requests[-1]
        self.assertEqual((path, headers["Authorization"]), ("/v1/chat/completions", "Bearer secret"))
        self.assertEqual(body["chat_template_kwargs"], {"enable_thinking": False})
        self.assertTrue(body["messages"][0]["content"][1]["image_url"]["url"].startswith("data:image/jpeg;base64,"))

    def test_strict_server_gets_a_plain_request(self) -> None:
        self.server.strict = True
        self.assertEqual(P.cmd_index(self.cfg), 0)
        self.assertEqual(P.search(self.cfg, ["table"])[1], 3)

    def test_model_without_vision(self) -> None:
        self.server.vision = False
        self.assertEqual(P.cmd_index(self.cfg), 3)
        self.assertEqual((self.progress()["errorCode"], self.server.photos_asked()), (P.NO_VISION, 0))

    def test_server_gone(self) -> None:
        self.cfg.url = "http://127.0.0.1:9/v1/chat/completions"
        self.assertEqual(P.cmd_index(self.cfg), 3)
        self.assertEqual(self.progress()["errorCode"], P.UNREACHABLE)

    def test_waits_for_the_chat(self) -> None:
        self.chat(1.0)
        run = threading.Thread(target=P.cmd_index, args=(self.cfg,))
        run.start()
        time.sleep(0.5)
        self.assertEqual((self.progress()["waiting"], self.server.requests), ("chat", []))
        run.join(20)
        self.assertEqual((self.progress()["done"], self.progress()["waiting"]), (3, ""))

    def test_chat_interrupts_a_photo(self) -> None:
        """The photo being described is dropped at once and done again later; a
        separate photo model leaves the memory."""
        self.cfg.api, self.cfg.url, self.cfg.unload = "ollama", self.server.url, True
        self.server.delay = 5
        run = threading.Thread(target=P.cmd_index, args=(self.cfg,))
        run.start()
        self.assertTrue(self.server.started.wait(10))
        self.chat(2.5)
        asked = time.monotonic()
        while self.progress().get("waiting") != "chat":
            self.assertLess(time.monotonic() - asked, 2)
            time.sleep(0.05)
        self.server.delay = 0
        run.join(20)
        self.assertEqual(self.progress()["done"], 3)
        self.assertEqual(self.server.photos_asked(), 4)
        db = P.connect(self.cfg)
        self.assertEqual(db.execute("SELECT COUNT(*) FROM photos WHERE error != ''").fetchone()[0], 0)
        db.close()
        unloads = [b for p, b, _ in self.server.requests if p == "/api/generate"]
        self.assertEqual(unloads[0], {"model": "m", "keep_alive": 0})

    def test_stop_while_waiting(self) -> None:
        self.chat(60)
        run = threading.Thread(target=P.cmd_index, args=(self.cfg,))
        run.start()
        time.sleep(0.3)
        self.cfg.stop_file.write_text("stop")
        run.join(5)
        self.assertFalse(run.is_alive())
        self.assertTrue(self.progress()["stopped"])

    def test_waits_for_the_graphics_card(self) -> None:
        load = mock.Mock()
        load.percent.side_effect = [96, 95, 12, 80, 9, 7]  # one quiet moment is not enough
        reasons: list[str] = []
        self.assertTrue(P.Gate(self.cfg, load).wait(reasons.append))
        self.assertEqual((reasons, load.percent.call_count), (["gpu", ""], 6))

    def test_stale_or_broken_chat_file(self) -> None:
        for text in ("", "x", str(time.time() - 1), str(time.time() + 9999)):
            self.cfg.chat_file.write_text(text)
            self.assertFalse(P.chat_busy(self.cfg), text)


class GpuLoadTest(unittest.TestCase):
    def test_engine_load(self) -> None:
        card, builtin = "0x00000000_0x000151A0", "0x00000000_0x00017A81"
        samples = [
            ("pid_9272_luid_0x00000000_0x000151a0_phys_0_eng_2_engtype_compute 0", 70.0),
            ("pid_4_luid_0x00000000_0x000151A0_phys_0_eng_2_engtype_Compute 0", 26.0),
            ("pid_4_luid_0x00000000_0x000151A0_phys_0_eng_0_engtype_3D", 6.0),
            ("pid_4_luid_0x00000000_0x000151A0_phys_0_eng_5_engtype_VideoDecode", 99.0),
            ("pid_4_luid_0x00000000_0x00017A81_phys_0_eng_0_engtype_3D", 13.0),
        ]
        self.assertEqual((gpu.engine_load(samples, card), gpu.engine_load(samples, builtin)), (96.0, 13.0))
        self.assertEqual(gpu.engine_load([], card), 0.0)


if __name__ == "__main__":
    unittest.main()
