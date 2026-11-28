"""Мост без лаунчера: строки протокола через каналы в памяти."""
import io
import json
import os
import queue
import sys
import threading
import unittest

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from smp_bridge import Bridge  # noqa: E402


class Pipe(io.TextIOBase):
    """Писатель, который кладёт каждую строку JSON в очередь."""

    def __init__(self):
        self.lines = queue.Queue()

    def write(self, text):
        self.lines.put(json.loads(text))
        return len(text)

    def take(self):
        return self.lines.get(timeout=5)


class Lines:
    """Читатель stdin: отдаёт строки, пока не закрыт."""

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
        self.calls.append(("пароль получен", len(password), gender))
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
        self.assertEqual(self.backend.calls, [("127.0.0.1", 7777, "Тони", None), ("пароль получен", 8, 2)])

    def test_cancel_and_bad_requests_become_errors(self):
        self.inp.put({"id": 1, "op": "launch", "host": "h", "port": 1, "nickname": "n"})
        req = self.out.take()["req"]
        self.inp.put({"reply": req, "cancel": True})
        self.assertEqual(self.out.take(), {"id": 1, "error": "Вход отменён"})
        self.inp.put({"id": 2, "op": "launch", "host": "h", "port": "1", "nickname": "n"})
        self.assertEqual(self.out.take(), {"id": 2, "error": "Неверный порт"})
        self.inp.put({"id": 3, "op": "format_disk"})
        self.assertEqual(self.out.take()["error"], "Неизвестная операция 'format_disk'")

    def test_wrong_gender_rejected(self):
        self.inp.put({"id": 1, "op": "launch", "host": "h", "port": 1, "nickname": "n"})
        req = self.out.take()["req"]
        self.inp.put({"reply": req, "password": "12345678", "gender": 0})
        self.assertEqual(self.out.take(), {"id": 1, "error": "Лаунчер прислал неверную форму входа"})


if __name__ == "__main__":
    unittest.main()
