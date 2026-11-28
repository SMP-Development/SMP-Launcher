"""Служба-макет для проверки лаунчера целиком: без SMP, сети и игры.

    smp-launcher.exe --host python -I bridge/demo_host.py

Backend спрашивает пароль через smp_account_ui, как настоящий, и сразу
«завершает» сеанс. Пароль ни с чем не сравнивается и не сохраняется.
"""
import os
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import smp_bridge  # noqa: E402


class DemoProcess:
    def __init__(self):
        self.polls = 0

    def poll(self):
        self.polls += 1
        return 0 if self.polls > 2 else None


class DemoBackend:
    def listings(self):
        return {"hosted": [
            {"address": "127.0.0.1:7777", "name": "Absolute RP · служба-макет"},
            {"address": "127.0.0.1:7778", "name": "Тестовый сервер · служба-макет"},
        ], "bans": []}

    def launch(self, host, port, nickname, credentials_path):
        import smp_account_ui
        if nickname == "бан":
            raise ValueError("Сервер заблокирован")
        smp_account_ui.credentials(nickname, False)
        return DemoProcess()


if __name__ == "__main__":
    smp_bridge.run(DemoBackend)
