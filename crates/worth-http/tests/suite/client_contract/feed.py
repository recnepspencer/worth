from hashlib import sha256
from http.client import HTTPConnection
import json
import os
from pathlib import Path
from urllib.parse import urlencode


def fetch(endpoint):
    conn = HTTPConnection(os.environ["BANK"], timeout=5)
    conn.request("GET", "/_devtools/client-contract/typescript/" + endpoint,
                 headers={"Authorization": "Bearer verified", "Connection": "close"})
    response = conn.getresponse()
    body = response.read()
    conn.close()
    assert response.status == 200, (endpoint, response.status)
    return body


def sync():
    manifest = json.loads(fetch("manifest"))
    assert manifest["contract_digest"] == os.environ["DIGEST"]
    files = manifest["files"]
    state = Path("owned.json")
    previous = set(json.loads(state.read_bytes())) if state.exists() else set()
    downloaded = set()
    for name, digest in files.items():
        path = Path(name)
        assert not path.is_absolute() and ".." not in path.parts and "\\" not in name
        if path.exists():
            assert name in previous
            if sha256(path.read_bytes()).hexdigest() == digest:
                continue
        body = fetch("file?" + urlencode({"path": name}))
        downloaded.add(name)
        assert sha256(body).hexdigest() == digest
        path.parent.mkdir(exist_ok=True)
        path.write_bytes(body)
    for name in previous - files.keys():
        Path(name).unlink()
    state.write_text(json.dumps(list(files)))
    return downloaded


untouched = [Path("routes/get_flags.ts"), Path("routes/post_flags.ts"), Path("runtime.ts")]
sibling = Path("routes/handwritten.ts")
retired = Path("routes/post_retired.ts")
old = 1_000_000_000_000_000_000
if os.environ["REVISION"] == "first":
    assert "routes/post_retired.ts" in sync() and retired.exists()
    sibling.write_bytes(b"mine")
    for path in untouched + [sibling]:
        os.utime(path, ns=(old, old))
    assert not sync()
else:
    assert sync() == {"index.ts", "routes/post_set_flag.ts"}
    assert not retired.exists() and sibling.read_bytes() == b"mine"
    assert not sync()
    assert all(path.stat().st_mtime_ns == old for path in untouched + [sibling])
