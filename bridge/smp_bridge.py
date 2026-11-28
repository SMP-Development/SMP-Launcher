"""Мост SMP Launcher ↔ backend SMP по контракту версии 1.

Лаунчер на Rust запускает службу SMP и говорит с ней строками JSON через
stdin/stdout. Этот модуль превращает прежний объект backend
(`listings()`, `launch(host, port, nickname, credentials_path)`) в такую службу,
а `smp_account_ui.credentials(name, enroll)` — в запрос формы входа в окне
лаунчера. Пароль передаётся только по каналу stdin процесса и не записывается.

Пример службы SMP (файл кладёт владелец SMP рядом со своим backend):

    import smp_bridge
    smp_bridge.run(lambda: MyProductionBackend())

`run` подменяет модуль `smp_account_ui` до создания backend, поэтому backend
импортирует его как обычно. Только стандартная библиотека Python 3.10+.
"""
import itertools
import json
import sys
import threading
import traceback
import types

PROTOCOL = 1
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

    # Замена smp_account_ui.credentials: спрашивает пароль в окне лаунчера.
    def credentials(self, name, enroll):
        req = next(self._prompts)
        slot = {"done": threading.Event(), "reply": None}
        with self._replies_lock:
            if self._closed:
                raise ValueError("Лаунчер закрыт")
            self._replies[req] = slot
        self.send({"event": "credentials", "req": req, "name": str(name), "enroll": bool(enroll)})
        slot["done"].wait()
        reply = slot["reply"]
        if not reply or reply.get("cancel"):
            raise ValueError("Вход отменён")
        password, gender = reply.get("password"), reply.get("gender", 0)
        if not isinstance(password, str) or gender not in ((1, 2) if enroll else (0,)):
            raise ValueError("Лаунчер прислал неверную форму входа")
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
            # Лаунчер закрыт: незавершённые формы входа считаются отменёнными.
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
            elif op == "listings":
                result = self.backend.listings()
            elif op == "launch":
                port = message["port"]
                if not isinstance(port, int) or isinstance(port, bool):
                    raise ValueError("Неверный порт")
                process = self.backend.launch(str(message["host"]), port, str(message["nickname"]),
                                              message.get("credentials"))
                session = next(self._sessions)
                watch = (process, session)
                result = {"session": session}
            else:
                raise ValueError(f"Неизвестная операция {op!r}")
            self.send({"id": mid, "ok": result})
            # Следить за процессом только после ответа: «exited» не обгонит запуск.
            if watch:
                threading.Thread(target=self._watch, args=watch, daemon=True).start()
        except (OSError, ValueError, KeyError, TypeError) as error:
            self.send({"id": mid, "error": str(error) or type(error).__name__})
        except Exception:
            traceback.print_exc(file=sys.stderr)
            self.send({"id": mid, "error": "Внутренняя ошибка службы SMP"})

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
    """Запустить службу: протокол идёт по настоящему stdout, print() backend — в stderr."""
    rfile = open(sys.stdin.fileno(), "r", encoding="utf-8", newline="\n", closefd=False)
    wfile = open(sys.stdout.fileno(), "w", encoding="utf-8", newline="\n", closefd=False)
    sys.stdout = sys.stderr
    bridge = Bridge(rfile=rfile, wfile=wfile)
    module = types.ModuleType("smp_account_ui")
    module.credentials = bridge.credentials
    sys.modules["smp_account_ui"] = module
    bridge.backend = make_backend()
    bridge.serve()
