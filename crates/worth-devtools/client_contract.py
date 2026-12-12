"""Serve or follow generated WORTH bundles. Run with -B and --help."""

import argparse
from contextlib import contextmanager
from hashlib import sha256
from hmac import compare_digest
from http.client import HTTPConnection, HTTPSConnection, HTTPException
from http.server import BaseHTTPRequestHandler, HTTPServer
import json
import os
from pathlib import Path
import re
import stat
import sys
from uuid import uuid4
import time
from urllib.parse import parse_qs, urlencode, urlsplit

MANIFEST = ".worth-client-manifest.json"
PREFIX = "/_devtools/client-contract/"
TARGETS = ("python", "typescript", "openapi")
FILE = re.compile(r"(?:index\.ts|__init__\.py|openapi\.json|"
                  r"(?:(?:routes|types)/[a-z0-9_]+|runtime|live|media)\.(?:ts|py))")
HEX = re.compile("[0-9a-f]{64}")


def digest(body: bytes) -> str:
    """The client-file wire format from ClientBundle::sync_dir."""
    h = sha256(b"worth.http.representation.v1\0")
    for data in (b"client-file", body):
        h.update(len(data).to_bytes(8, "little"))
        h.update(data)
    return h.hexdigest()


class LegacyManifest(ValueError):
    def __init__(self, source: Path | str):
        super().__init__(f"{source}: legacy client manifest. Move the existing output directory "
                         "aside and regenerate into a fresh directory at the same path.")


def valid_entry(name: str, value: object) -> bool:
    return bool(FILE.fullmatch(name) and isinstance(value, str) and HEX.fullmatch(value))


def manifest(raw: bytes, source: Path | str = MANIFEST) -> dict[str, str]:
    data = json.loads(raw)
    if isinstance(data, dict) and all(valid_entry(k, v) for k, v in data.items()):
        raise LegacyManifest(source)
    if (not isinstance(data, dict) or data.keys() != {"contract_digest", "files"}
            or not isinstance(data["contract_digest"], str) or not HEX.fullmatch(data["contract_digest"]) or not isinstance(data["files"], dict)):
        raise ValueError("invalid contract manifest")
    for name, value in data["files"].items():
        if not valid_entry(name, value):
            raise ValueError(f"invalid manifest entry {name!r}")
    return data["files"]


def check(path: Path, directory: bool) -> None:
    try:
        info = path.lstat()
    except FileNotFoundError:
        return
    if (getattr(info, "st_file_attributes", 0) & stat.FILE_ATTRIBUTE_REPARSE_POINT
            or not (stat.S_ISDIR if directory else stat.S_ISREG)(info.st_mode)):
        raise ValueError(f"{path} is a link or unexpected file type")


def root_dir(path: Path) -> Path:
    if ".." in path.parts:
        raise ValueError(f"parent traversal in {path}")
    path = path.absolute()
    for ancestor in reversed(path.parents):
        check(ancestor, True)
    check(path, True)
    return path


def read(path: Path) -> bytes | None:
    check(path.parent, True)
    check(path, False)
    try:
        return path.read_bytes()
    except FileNotFoundError:
        return None


def feed(root: Path, token: str, port: int) -> HTTPServer:
    """Expose only files covered by the latest published manifest."""
    class Handler(BaseHTTPRequestHandler):
        def do_GET(self):
            if not compare_digest(self.headers.get("Authorization", ""), "Bearer " + token):
                self.send_error(401)
                return
            request = urlsplit(self.path)
            target, _, endpoint = request.path.removeprefix(PREFIX).partition("/")
            if not request.path.startswith(PREFIX) or target not in TARGETS:
                self.send_error(404)
                return
            try:
                source = root_dir(root / target)
                raw = read(source / MANIFEST)
                if raw is None:
                    self.send_error(404)
                    return
                files = manifest(raw, source / MANIFEST)
                if endpoint == "manifest" and not request.query:
                    body = raw
                    mime = "application/json"
                elif endpoint == "file":
                    params = parse_qs(request.query, strict_parsing=True)
                    names = params.get("path", [])
                    if len(params) != 1 or len(names) != 1 or names[0] not in files:
                        self.send_error(404)
                        return
                    name = names[0]
                    body = read(source / name)
                    if body is None or digest(body) != files[name]:
                        self.send_error(409)
                        return
                    mime = "text/plain; charset=utf-8"
                else:
                    self.send_error(404)
                    return
            except LegacyManifest as error:
                self.log_error("%s", error)
                self.send_error(410)
                return
            except (ValueError, OSError):
                self.send_error(409)
                return
            self.send_response(200)
            self.send_header("Content-Type", mime)
            self.send_header("Content-Length", str(len(body)))
            self.send_header("Cache-Control", "no-store")
            self.end_headers()
            self.wfile.write(body)

    return HTTPServer(("127.0.0.1", port), Handler)


def downloader(url: str, target: str, token: str):
    origin = urlsplit(url)
    if (origin.scheme not in ("http", "https") or not origin.hostname
            or origin.path not in ("", "/") or origin.query or origin.fragment):
        raise ValueError("expected an HTTP(S) origin")
    connection = HTTPSConnection if origin.scheme == "https" else HTTPConnection

    def fetch(endpoint: str) -> bytes:
        conn = connection(origin.netloc, timeout=10)
        try:
            conn.request("GET", PREFIX + target + "/" + endpoint,
                         headers={"Authorization": "Bearer " + token})
            response = conn.getresponse()
            if response.status == 410:
                raise LegacyManifest(f"server output for {target}")
            if response.status != 200:
                raise OSError(f"{endpoint} returned HTTP {response.status}")
            return response.read()
        finally:
            conn.close()
    return fetch


@contextmanager
def writer(root: Path):
    root.mkdir(parents=True, exist_ok=True)
    root = root.resolve()
    directory = root.with_name(".worth-client-sync")
    check(directory, True)
    directory.mkdir(exist_ok=True)
    lock = directory / root.name
    check(lock, False)
    # Compatible with Rust File::lock. Close releases the lock even after
    # process death. Never unlink a lock that another writer can be waiting on.
    with lock.open("a+b") as handle:
        if os.name == "nt":
            import msvcrt
            handle.seek(0)
            msvcrt.locking(handle.fileno(), msvcrt.LK_LOCK, 1)
        else:
            import fcntl
            fcntl.flock(handle, fcntl.LOCK_EX)
        yield


def replace(path: Path, body: bytes) -> None:
    path.parent.mkdir(exist_ok=True)
    temp = path.with_name(f".worth-{uuid4().hex}.tmp")
    # Exclusive normal creation honors the same umask as startup sync.
    f = temp.open("xb")
    try:
        with f:
            f.write(body)
        temp.replace(path)
    finally:
        temp.unlink(missing_ok=True)


def synchronize(root: Path, fetch, last: bytes | None = None) -> bytes:
    """Serialize the read, download, preflight and publish across processes."""
    with writer(root_dir(root)):
        raw = fetch("manifest")
        state = root / MANIFEST
        previous = read(state)
        if raw == last == previous:
            return raw
        files = manifest(raw)
        owned = manifest(previous, state) if previous is not None else {}
        pending = {}
        retired = []
        for name in sorted(files.keys() | owned.keys()):
            path = root / name
            current = read(path)
            actual_digest = digest(current) if current is not None else None
            if actual_digest == files.get(name):
                continue
            if current is not None and actual_digest != owned.get(name):
                raise ValueError(f"{path} is untracked or modified")
            if name not in files:
                if current is not None:
                    retired.append(path)
            else:
                body = fetch("file?" + urlencode({"path": name}))
                if digest(body) != files[name]:
                    raise ValueError(f"changed during download: {name}")
                pending[path] = body
        # A developer can edit a module while the downloads are in flight.
        for path in [*pending, *retired]:
            actual = read(path)
            if actual is not None and actual != pending.get(path) and digest(actual) != owned.get(path.relative_to(root).as_posix()):
                raise ValueError(f"{path} changed during download")
        for path, body in pending.items():
            replace(path, body)
        for path in retired:
            path.unlink()
        if previous != raw:
            replace(state, raw)
        return raw


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    modes = parser.add_subparsers(required=True, dest="mode")
    serve = modes.add_parser("serve", help="serve ROOT/{python,typescript,openapi} on loopback")
    serve.add_argument("root", type=Path)
    serve.add_argument("--port", type=int, default=8765)
    watch = modes.add_parser("watch", help="sync a target on each server rebuild")
    watch.add_argument("target", choices=TARGETS)
    watch.add_argument("output", type=Path)
    watch.add_argument("--url", default="http://127.0.0.1:8765")
    watch.add_argument("--once", action="store_true")
    args = parser.parse_args()
    token = os.environ.get("WORTH_CLIENT_TOKEN")
    if not token:
        parser.error("set WORTH_CLIENT_TOKEN for the feed and watcher")
    if args.mode == "serve":
        with feed(args.root, token, args.port) as server:
            server.serve_forever()
    else:
        fetch = downloader(args.url, args.target, token)
        last = None
        while True:
            try:
                current = synchronize(args.output, fetch, last)
                if current != last:
                    print(json.loads(current)["contract_digest"], flush=True)
                last = current
                if args.once:
                    return
            except LegacyManifest as error:
                parser.error(str(error))
            except (OSError, ValueError, HTTPException) as error:
                if args.once:
                    raise
                print(error, file=sys.stderr)
            time.sleep(1)


if __name__ == "__main__":
    main()
