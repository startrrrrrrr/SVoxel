"""Optional local SVoxel M4 adapter. One client per workspace. Standard library only."""
import json
from pathlib import Path
import queue
import subprocess
import threading


class Workbench:
    """Use as a context manager. Heartbeats never go to the language model."""

    def __init__(self, exe, directory, workspace_id, timeout=20):
        self.timeout = timeout
        self._write_lock = threading.Lock()
        self._request_lock = threading.Lock()
        self._replies = queue.Queue()
        self._proc = subprocess.Popen(
            [str(Path(exe).resolve()), "--workspace", str(Path(directory).resolve()),
             "--session", workspace_id],
            stdin=subprocess.PIPE, stdout=subprocess.PIPE,
            creationflags=getattr(subprocess, "CREATE_NO_WINDOW", 0))
        self._thread = threading.Thread(target=self._pump, daemon=True)
        self._thread.start()
        try:
            self.ready = self._get()
            if (self.ready.get("event") != "ready" or not self.ready.get("ok")
                    or self.ready.get("workspace_id") != workspace_id):
                raise ConnectionError(str(self.ready))
        except BaseException:
            self.close()
            raise

    def _write(self, obj):
        raw = json.dumps(obj, ensure_ascii=False, separators=(",", ":"), allow_nan=False).encode()
        if len(raw) > 16 * 1024 * 1024:
            raise ValueError("Request exceeds 16 MiB")
        with self._write_lock:
            self._proc.stdin.write(raw + b"\n")
            self._proc.stdin.flush()

    def _pump(self):
        try:
            for line in self._proc.stdout:
                message = json.loads(line)
                if message.get("event") == "ping":
                    self._write({"op": "pong", "token": message["token"]})
                else:
                    self._replies.put(message)
        except (OSError, ValueError, KeyError):
            pass
        finally:
            self._replies.put(None)

    def _get(self):
        try:
            reply = self._replies.get(timeout=self.timeout)
        except queue.Empty as exc:
            # Do not associate a late reply with another request.
            self.close()
            raise TimeoutError("Check current state before retrying") from exc
        if reply is None:
            raise ConnectionError("Workbench disconnected")
        return reply

    def request(self, obj):
        if obj.get("op") in ("pong", "disconnect"):
            raise ValueError("Reserved session operation")
        with self._request_lock:
            self._write(obj)
            return self._get()

    def analyzing(self, active=True):
        """Call when the client actually starts or ends analysis."""
        return self.request({"op": "activity", "state": "analyzing" if active else "idle"})

    def close(self):
        with self._write_lock:
            try:
                self._proc.stdin.close()  # EOF releases the workspace session.
            except OSError:
                pass
        try:
            self._proc.wait(timeout=10)
        except subprocess.TimeoutExpired:
            self._proc.kill()
            self._proc.wait()
        self._thread.join(timeout=2)
        self._proc.stdout.close()

    def __enter__(self):
        return self

    def __exit__(self, *_):
        self.close()
