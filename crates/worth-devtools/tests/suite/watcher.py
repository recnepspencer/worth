from concurrent.futures import ThreadPoolExecutor
import json
from pathlib import Path
import subprocess
import sys
from tempfile import TemporaryDirectory
from threading import Event
from urllib.parse import unquote

from client_contract import digest, MANIFEST, synchronize


def revision(contents):
    def fetch(endpoint):
        if endpoint == "manifest":
            files = {name: digest(body) for name, body in contents.items()}
            return json.dumps({"contract_digest": digest(json.dumps(files).encode()), "files": files}).encode()
        return contents[unquote(endpoint.split("=")[1])]
    return fetch


with TemporaryDirectory() as tmp, ThreadPoolExecutor(2) as pool:
    root = Path(tmp).resolve() / "output"
    entered, release, waiting, started = Event(), Event(), Event(), Event()
    first = revision({"runtime.py": b"first", "routes/get_old.py": b"old"})
    second = revision({"runtime.py": b"next", "routes/get_new.py": b"new"})

    def slow(endpoint):
        if endpoint.startswith("file?"):
            entered.set()
            assert release.wait(5)
        return first(endpoint)

    def overlap():
        def fetch(endpoint):
            started.set()
            return second(endpoint)
        waiting.set()
        return synchronize(root, fetch)

    a = pool.submit(synchronize, root, slow)
    assert entered.wait(5)
    b = pool.submit(overlap)
    assert waiting.wait(5)
    try:
        assert not started.wait(0.2), "second watcher entered during the first download"
    finally:
        release.set()
    a.result()
    b.result()
    assert (root / MANIFEST).read_bytes() == second("manifest")
    assert (root / "runtime.py").read_bytes() == b"next"
    assert not (root / "routes/get_old.py").exists()
    path = root / "routes/get_new.py"
    assert path.read_bytes() == b"new"
    path.write_bytes(b"mine")
    for source in (first, revision({"routes/get_new.py": b"updated"})):
        try:
            synchronize(root, source)
            raise AssertionError("overwrote a local edit")
        except ValueError as error:
            assert str(path) in str(error)
        assert path.read_bytes() == b"mine"
        assert (root / MANIFEST).read_bytes() == second("manifest")
        assert not (root / "routes/get_old.py").exists()

with TemporaryDirectory() as tmp:
    root = Path(tmp).resolve() / "output"
    route = root / "runtime.py"
    # Simulate termination after publishing a module but before the manifest.
    subprocess.run([sys.executable, "-B", "-c", """
from client_contract import writer
import os, sys
from pathlib import Path
root = Path(sys.argv[1])
with writer(root):
    (root / "runtime.py").write_bytes(b"first")
    os._exit(0)
""", str(root)], check=True)
    normal_mode = route.stat().st_mode
    synchronize(root, first)
    assert (root / MANIFEST).stat().st_mode == normal_mode
    route.write_bytes(b"next")
    (root / ".worth-client-sync").mkdir(exist_ok=True)
    synchronize(root, second)
    assert (root / MANIFEST).read_bytes() == second("manifest")
    assert (root / "routes/get_new.py").stat().st_mode == normal_mode

with TemporaryDirectory() as tmp:
    root = Path(tmp).resolve() / "output"
    root.mkdir()
    state = root / MANIFEST
    route = root / "runtime.py"
    route.write_bytes(b"keep")
    for legacy in ({}, {"runtime.py": digest(b"keep")}):
        raw = json.dumps(legacy).encode()
        state.write_bytes(raw)
        try:
            synchronize(root, first)
            raise AssertionError("accepted legacy manifest")
        except ValueError as error:
            message = str(error)
            assert str(state) in message and "legacy" in message and "fresh directory" in message, message
        assert state.read_bytes() == raw and route.read_bytes() == b"keep"
        assert not (root / "routes").exists()
