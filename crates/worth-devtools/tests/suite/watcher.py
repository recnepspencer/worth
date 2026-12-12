from concurrent.futures import ThreadPoolExecutor
import json
from pathlib import Path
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
    root = Path(tmp).resolve()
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
