"""Bridge between SMP Launcher ↔ SMP backend under protocol version 1.

The Rust launcher starts the SMP service and talks to it with JSON lines over
stdin/stdout. This module turns the old backend object
(`listings()`, `launch(host, port, nickname, credentials_path)`) into such a
service, and `smp_account_ui.credentials(name, enroll)` into a login form
request in the launcher window. The password is sent only through the process
stdin channel and is not recorded.

Example SMP service (the owner of SMP places this file next to their backend):

    import smp_bridge
    smp_bridge.run(lambda: MyProductionBackend())

`run` replaces the `smp_account_ui` module before the backend is created, so
the backend imports it as usual. Only the Python 3.10+ standard library.
"""
import itertools
import json
import os
import sys
import threading
import traceback
import types

PROTOCOL = 1


def english():
    """The launcher passes its language as SMP_LANG ("ru" or "en")."""
    return not os.environ.get("SMP_LANG", "ru").strip().lower().startswith("ru")
POLL_SECONDS = 0.5


class Bridge:
    def __init__(self, backend=None, rfile=None, wfile=None):
        self.backend = backend
        self.rfile = rfile
        self.wfile = wfile
        self._write = threading.Lock()
        self._replies = {}
        self._replies_lock = threading.Lock()
        self._prompts = itertools.count(1)
        self._sessions = itertools.count(1)
        self._closed = False

    def send(self, message):
        line = json.dumps(message, ensure_ascii=False) + "\n"
        with self._write:
            self.wfile.write(line)
            self.wfile.flush()

    # Replacement for smp_account_ui.credentials: asks for the password in the launcher window.
    def credentials(self, name, enroll):
        req = next(self._prompts)
        slot = {"done": threading.Event(), "reply": None}
        with self._replies_lock:
            if self._closed:
                raise ValueError("Launcher is closed")
            self._replies[req] = slot
        self.send({"event": "credentials", "req": req, "name": str(name), "enroll": bool(enroll)})
        slot["done"].wait()
        reply = slot["reply"]
        if not reply or reply.get("cancel"):
            raise ValueError("Login canceled")
        password, gender = reply.get("password"), reply.get("gender", 0)
        if not isinstance(password, str) or (gender not in (1, 2) if enroll else gender != 0):
            raise ValueError("Launcher sent an invalid login form")
        return password, gender

    def serve(self):
        try:
            for line in self.rfile:
                try:
                    message = json.loads(line)
                except ValueError:
                    continue
                if not isinstance(message, dict):
                    continue
                if "reply" in message:
                    self._deliver(message)
                elif "op" in message:
                    threading.Thread(target=self._handle, args=(message,), daemon=True).start()
        finally:
            # Launcher closed: unfinished login forms are treated as canceled.
            with self._replies_lock:
                self._closed = True
                slots, self._replies = list(self._replies.values()), {}
            for slot in slots:
                slot["done"].set()

    def _deliver(self, message):
        with self._replies_lock:
            slot = self._replies.pop(message.get("reply"), None)
        if slot:
            slot["reply"] = message
            slot["done"].set()

    def _handle(self, message):
        mid = message.get("id")
        watch = None
        try:
            op = message["op"]
            if op == "hello":
                result = {"protocol": PROTOCOL}
            elif op == "probe":
                port=message.get("port")
                if type(port) is not int or not 1<=port<=65535 or not isinstance(message.get("host"),str):
                    raise ValueError("Invalid server address")
                result=self.backend.probe(message["host"],port)
            elif op == "listings":
                result = self.backend.listings()
            elif op in ("launch", "launch_hydra", "launch_darner", "launch_kemerd", "launch_neptune", "launch_larp"):
                port = message["port"]
                if not isinstance(port, int) or isinstance(port, bool):
                    raise ValueError("Invalid port")
                args = (str(message["host"]), port, str(message["nickname"]), message.get("credentials"))
                resolution = message.get("resolution")
                options = {"project": op.removeprefix("launch_")} if op != "launch" else {}
                if resolution is None:
                    process = self.backend.launch(*args, **options)
                elif not isinstance(resolution, str) or resolution not in (
                        "640x360", "960x540", "1280x720", "1664x936", "1920x1080", "2560x1440", "3840x2160"):
                    raise ValueError("Invalid game resolution." if english() else "Недопустимое разрешение игры.")
                else:
                    process = self.backend.launch(*args, resolution=resolution, **options)
                session = next(self._sessions)
                watch = (process, session)
                result = {"session": session}
            else:
                raise ValueError(f"Unknown operation {op!r}")
            self.send({"id": mid, "ok": result})
            # Watch the process only after replying: "exited" won't outrun launch.
            if watch:
                threading.Thread(target=self._watch, args=watch, daemon=True).start()
        except (OSError, ValueError, KeyError, TypeError) as error:
            self.send({"id": mid, "error": str(error) or type(error).__name__})
        except Exception:
            traceback.print_exc(file=sys.stderr)
            self.send({"id": mid, "error": "Internal SMP service error"})

    def _watch(self, process, session):
        import time
        while True:
            try:
                code = process.poll()
            except Exception as error:
                self.send({"event": "exited", "session": session, "code": -1, "error": str(error)})
                return
            if code is not None:
                self.send({"event": "exited", "session": session, "code": int(code)})
                return
            time.sleep(POLL_SECONDS)


def run(make_backend):
    """Start the service: protocol goes through real stdout, backend print() goes to stderr."""
    rfile = open(sys.stdin.fileno(), "r", encoding="utf-8", newline="\n", closefd=False)
    wfile = open(sys.stdout.fileno(), "w", encoding="utf-8", newline="\n", closefd=False)
    sys.stdout = sys.stderr
    bridge = Bridge(rfile=rfile, wfile=wfile)
    module = types.ModuleType("smp_account_ui")
    module.credentials = bridge.credentials
    sys.modules["smp_account_ui"] = module
    bridge.backend = make_backend()
    bridge.serve()
