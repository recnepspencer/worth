"""Release court. Pass the compiled worth-net replica example as argv[1]."""
import contextlib
from pathlib import Path
import queue
import socket
import subprocess
import sys
import tempfile
import threading
import time


class Operator:
    def __init__(self, role, root, port):
        self.child = subprocess.Popen(
            [Path(sys.argv[1]).resolve(), role, root, str(port)],
            stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True,
        )
        self.lines = queue.Queue()
        threading.Thread(target=self.pump, daemon=True).start()
        try:
            assert self.receive() == "ready"
        except BaseException:
            self.kill()
            raise

    def pump(self):
        for line in self.child.stdout:
            self.lines.put(line.rstrip())
        self.lines.put(None)

    def receive(self):
        answer = self.lines.get(timeout=180)
        if answer is None:
            raise RuntimeError("operator exited unexpectedly")
        return answer

    def call(self, command):
        self.child.stdin.write(command + "\n")
        self.child.stdin.flush()
        return self.receive()

    def kill(self):
        if self.child.poll() is None:
            self.child.kill()
        self.child.wait(timeout=10)

    def stop(self):
        self.child.stdin.write("quit\n")
        self.child.stdin.flush()
        assert self.child.wait(timeout=20) == 0


def remote(source, follower):
    until = time.monotonic() + 180
    while time.monotonic() < until:
        if source.call("read") == "matched remote=true":
            return
        time.sleep(0.05)
    raise RuntimeError((source.call("status"), follower.call("status")))


class Relay:
    """Pauses or delays opaque TCP traffic without interpreting TLS."""
    def __init__(self, destination):
        self.destination = destination
        self.delay = 0
        self.forward = threading.Event()
        self.forward.set()
        self.listener = socket.create_server(("127.0.0.1", 0))
        self.port = self.listener.getsockname()[1]
        threading.Thread(target=self.accept, daemon=True).start()

    def accept(self):
        while True:
            try:
                left, _ = self.listener.accept()
            except OSError:
                return
            try:
                right = socket.create_connection(("127.0.0.1", self.destination))
            except OSError:
                left.close()
                continue
            for sock in (left, right):
                sock.setsockopt(socket.IPPROTO_TCP, socket.TCP_NODELAY, 1)
            for pair in ((left, right), (right, left)):
                threading.Thread(target=self.copy, args=pair, daemon=True).start()

    def copy(self, src, dst):
        with src, dst, contextlib.suppress(OSError):
            while block := src.recv(16384):
                self.forward.wait()
                if self.delay:
                    time.sleep(self.delay)
                dst.sendall(block)
            dst.shutdown(socket.SHUT_RDWR)

    def close(self):
        self.forward.set()
        self.listener.close()


def exercise(root, cleanup):
    with socket.create_server(("127.0.0.1", 0)) as reserve:
        port = reserve.getsockname()[1]
    relay = Relay(port)
    cleanup.callback(relay.close)

    def start(role):
        operator = Operator(role, root, port if role == "source" else relay.port)
        cleanup.callback(operator.kill)
        return operator

    source = start("source")
    assert source.call("blob 1" if "--small" in sys.argv else "blob 33") == "ok"
    follower = start("follower")
    remote(source, follower)
    print("enrollment passed", flush=True)
    relay.forward.clear()
    for i in range(4):
        before = time.monotonic()
        assert source.call("read") == "matched remote=false"
        if i:
            assert time.monotonic() - before < 0.4
    assert source.call("set 67") == "ok"
    relay.forward.set()
    remote(source, follower)
    relay.delay = 0.02
    before = time.monotonic()
    assert source.call("burst 30") == "ok"
    written = time.monotonic()
    assert source.call("read").startswith("matched ")
    relay.delay = 0
    remote(source, follower)
    print("248 writes", written - before, "catch up", time.monotonic() - written, flush=True)

    # Crash with a large dependency in transit. Reuse only verified custody.
    relay.delay = 0.01
    assert source.call("blob 2" if "--small" in sys.argv else "blob 34") == "ok"
    time.sleep(0.35)
    follower.kill()
    assert source.call("read") == "matched remote=false"
    relay.delay = 0
    follower = start("follower")
    remote(source, follower)
    for lag in (1, 2, 5):
        follower.kill()
        for n in range(lag):
            assert source.call(f"set {lag * 10 + n}") == "ok"
            assert source.call("checkpoint") == "ok"
        follower = start("follower")
        if lag == 5:
            # Observe the control on each end as it happens. A later timeout
            # during disk verification can legitimately change last_issue.
            for peer in (source, follower):
                until = time.monotonic() + 30
                while "Reseeding" not in peer.call("status"):
                    if time.monotonic() >= until:
                        raise RuntimeError(peer.call("status"))
                    time.sleep(0.02)
        remote(source, follower)
        assert ("reseeds: 1" if lag == 5 else "reseeds: 0") in follower.call("status")
    assert "reseeds: 1" in source.call("status")
    print("checkpoint interruptions passed", flush=True)
    source.kill()
    source = start("source")
    remote(source, follower)
    follower.stop()
    source.stop()


def live_seed(root, cleanup):
    with socket.create_server(("127.0.0.1", 0)) as reserve:
        port = reserve.getsockname()[1]
    source = Operator("source", root, port)
    cleanup.callback(source.kill)
    assert source.call("archive") == "ok"
    assert source.call("set 93") == "ok"
    assert source.call("hold 94") == "ok"
    follower = Operator("follower", root, port)
    cleanup.callback(follower.kill)
    remote(source, follower)
    assert source.call("close") == "ok"
    remote(source, follower)
    follower.stop()
    # The archive is deliberately behind. A graceful close would require draining it.
    source.kill()
    print("lagging archive and live gesture passed", flush=True)


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as tmp, contextlib.ExitStack() as stack:
        live_seed(Path(tmp), stack)
    with tempfile.TemporaryDirectory() as tmp, contextlib.ExitStack() as stack:
        exercise(Path(tmp), stack)
