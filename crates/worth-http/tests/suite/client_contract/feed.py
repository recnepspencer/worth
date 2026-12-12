from pathlib import Path
from threading import Thread
import os

from client_contract import MANIFEST, feed, downloader, synchronize

output = Path("output")
sibling = output / "routes/handwritten.py"
retired = output / "routes/post_retired.py"
untouched = output / "routes/get_flags.py"
old = 1_000_000_000_000_000_000
requests = []
with feed(Path("server"), "dev", 0) as server:
    thread = Thread(target=server.serve_forever, args=(0.01,))
    thread.start()
    try:
        origin = f"http://127.0.0.1:{server.server_port}"
        fetch = downloader(origin, "python", "dev")

        legacy = Path("server/openapi")
        legacy.mkdir(exist_ok=True)
        (legacy / MANIFEST).write_text("{}", encoding="utf-8")
        try:
            downloader(origin, "openapi", "dev")("manifest")
            raise AssertionError("served a legacy manifest")
        except (ValueError, OSError) as error:
            assert "legacy" in str(error) and "fresh directory" in str(error), error

        def observed(endpoint):
            requests.append(endpoint)
            return fetch(endpoint)

        raw = synchronize(output, observed)
        if os.environ["REVISION"] == "first":
            assert retired.exists()
            sibling.write_bytes(b"mine")
            os.utime(untouched, ns=(old, old))
        else:
            assert requests == ["manifest", "file?path=__init__.py", "file?path=routes%2Fpost_set_flag.py"]
            assert not retired.exists() and sibling.read_bytes() == b"mine"
            assert untouched.stat().st_mtime_ns == old
        requests.clear()
        synchronize(output, observed, raw)
        assert requests == ["manifest"]
        for token, endpoint, code in [("wrong", "manifest", 401), ("dev", "file?path=../runtime.py", 404),
                                      ("dev", "file?path=routes%2Fhandwritten.py", 404)]:
            try:
                downloader(origin, "python", token)(endpoint)
                raise AssertionError("unexpected file")
            except OSError as exc:
                assert str(code) in str(exc)
    finally:
        server.shutdown()
        thread.join()
