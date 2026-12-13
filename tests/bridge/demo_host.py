"""Mock service for testing the launcher end to end: no SMP, network, or game.

    smp-launcher.exe --host python -I tests/bridge/demo_host.py

The backend asks for a password through `smp_account_ui`, like the real one, and immediately
“ends” the session. The password is not checked against anything and is not saved.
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
            {"address": "127.0.0.1:7777", "name": "Leonida RP · demo service"},
            {"address": "127.0.0.1:7778", "name": "Test server · demo service"},
        ], "bans": []}

    def probe(self, host, port):
        if port == 7777:
            return {"smp": "0.9.0", "players": 42, "max_players": 150}
        if port == 7778:
            return {"smp": "0.3.1"}
        raise ConnectionError("No answer")

    def launch(self, host, port, nickname, credentials_path, resolution=None):
        import smp_account_ui
        if nickname == "бан":
            raise ValueError("Сервер заблокирован")
        smp_account_ui.credentials(nickname, False)
        return DemoProcess()


if __name__ == "__main__":
    smp_bridge.run(DemoBackend)
