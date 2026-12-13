"""Bridge without the launcher: protocol lines through in-memory channels."""
import io
import json
import os
import queue
import sys
import threading
import unittest

sys.path.insert(0, os.path.join(os.path.dirname(os.path.dirname(os.path.abspath(__file__))), "tests", "bridge"))
from smp_bridge import Bridge  # noqa: E402


class Pipe(io.TextIOBase):
    """Writer that puts each JSON line into a queue."""

    def __init__(self):
        self.lines = queue.Queue()

    def write(self, text):
        self.lines.put(json.loads(text))
        return len(text)

    def take(self):
        return self.lines.get(timeout=5)


class Lines:
    """stdin reader: yields lines until closed."""

    def __init__(self):
        self.q = queue.Queue()

    def put(self, message):
        self.q.put(json.dumps(message) + "\n")

    def close(self):
        self.q.put(None)

    def __iter__(self):
        while (line := self.q.get()) is not None:
            yield line


class Process:
    def __init__(self, code):
        self.code = code

    def poll(self):
        return self.code


class Backend:
    def __init__(self, bridge):
        self.bridge = bridge
        self.calls = []

    def listings(self):
        return {"hosted": [{"address": "127.0.0.1:7777", "name": "A"}], "bans": []}

    def launch(self, host, port, nickname, credentials_path):
        self.calls.append((host, port, nickname, credentials_path))
        password, gender = self.bridge.credentials(nickname, True)
        self.calls.append(("password received", len(password), gender))
        return Process(3)


class BridgeTests(unittest.TestCase):
    def setUp(self):
        self.out, self.inp = Pipe(), Lines()
        self.bridge = Bridge(rfile=self.inp, wfile=self.out)
        self.backend = self.bridge.backend = Backend(self.bridge)
        self.thread = threading.Thread(target=self.bridge.serve, daemon=True)
        self.thread.start()

    def tearDown(self):
        self.inp.close()
        self.thread.join(5)

    def test_listings(self):
        self.inp.put({"id": 7, "op": "listings"})
        self.assertEqual(self.out.take(), {"id": 7, "ok": self.backend.listings()})

    def test_launch_asks_password_then_reports_exit(self):
        self.inp.put({"id": 1, "op": "launch", "host": "127.0.0.1", "port": 7777, "nickname": "Тони", "credentials": None})
        ask = self.out.take()
        self.assertEqual(ask, {"event": "credentials", "req": 1, "name": "Тони", "enroll": True})
        self.inp.put({"reply": 1, "password": "12345678", "gender": 2})
        self.assertEqual(self.out.take(), {"id": 1, "ok": {"session": 1}})
        self.assertEqual(self.out.take(), {"event": "exited", "session": 1, "code": 3})
        self.assertEqual(self.backend.calls, [("127.0.0.1", 7777, "Тони", None), ("password received", 8, 2)])

    def test_cancel_and_bad_requests_become_errors(self):
        self.inp.put({"id": 1, "op": "launch", "host": "h", "port": 1, "nickname": "n"})
        req = self.out.take()["req"]
        self.inp.put({"reply": req, "cancel": True})
        self.assertEqual(self.out.take(), {"id": 1, "error": "Login canceled"})
        self.inp.put({"id": 2, "op": "launch", "host": "h", "port": "1", "nickname": "n"})
        self.assertEqual(self.out.take(), {"id": 2, "error": "Invalid port"})
        self.inp.put({"id": 3, "op": "format_disk"})
        self.assertEqual(self.out.take()["error"], "Unknown operation 'format_disk'")

    def test_resolution_reaches_the_local_launch(self):
        calls = []
        self.backend.launch = lambda *args, resolution: calls.append((args, resolution)) or Process(0)
        self.inp.put({"id": 25, "op": "launch", "host": "h", "port": 1, "nickname": "n", "resolution": "640x360"})
        self.assertEqual(self.out.take()["ok"]["session"], 1)
        self.assertEqual(calls, [(("h", 1, "n", None), "640x360")])

    def test_selected_project_and_resolution_reach_the_same_launch(self):
        calls = []
        self.backend.launch = lambda *args, **options: calls.append(options) or Process(0)
        for session, project in enumerate(("larp",), 1):
            with self.subTest(project=project):
                self.inp.put({"id": 27, "op": "launch_" + project, "host": "h", "port": 1,
                              "nickname": "n", "resolution": "640x360"})
                reply = self.out.take()
                while "id" not in reply:
                    reply = self.out.take()
                self.assertEqual(reply["ok"]["session"], session)
                self.assertEqual(calls[-1], {"project": project, "resolution": "640x360"})

    def test_unknown_resolution_cannot_launch(self):
        self.inp.put({"id": 26, "op": "launch", "host": "h", "port": 1, "nickname": "n", "resolution": "41x1"})
        self.assertRegex(self.out.take()["error"], "разрешение|resolution")
        self.assertFalse(self.backend.calls)

    def test_wrong_gender_rejected(self):
        self.inp.put({"id": 1, "op": "launch", "host": "h", "port": 1, "nickname": "n"})
        req = self.out.take()["req"]
        self.inp.put({"reply": req, "password": "12345678", "gender": 0})
        self.assertEqual(self.out.take(), {"id": 1, "error": "Launcher sent an invalid login form"})


if __name__ == "__main__":
    unittest.main()
