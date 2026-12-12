from dataclasses import asdict
import json
from http.client import HTTPConnection
from os import environ

from client import post_local, post_local_input, post_local_output
from client import (live_regions, Response, get_board, get_flags, get_owners, post_flags,
                    post_flags_input, post_flags_output, post_wide, post_wide_input)


def request(method, path, body=None, headers=None, *, identity="verified"):
    conn = HTTPConnection(environ["BANK"], timeout=5)
    conn.request(method, path, body, {**(headers or {}), "Authorization": "Bearer " + identity, "Connection": "close"})
    reply = conn.getresponse()
    response = Response(reply.status, reply.read().decode(), reply.getheader("ETag"))
    conn.close()
    return response


reset, delta, fresh = json.loads(environ["REGIONS"])
regions = live_regions.hold(lambda _: None)
regions.receive(reset)
regions.receive(delta)
latest = live_regions.decode(fresh).value
assert [b.key for b in regions.page] == [-(2**63), 4]
assert regions.page == latest.page and regions.cursor == latest.cursor

empty = post_local(request, post_local_input())
assert empty.ok and empty.value == post_local_output()
extra = Response(200, '{"outcome":"Executed","result":{"unexpected":true}}')
assert post_local(lambda *_: extra, post_local_input()).kind == "decode"

page = get_owners(request)
assert page.etag.startswith('"') and page.etag.endswith('"')
assert len(page.page) == 1
owner = page.page[0]
assert isinstance(owner.id, str) and isinstance(owner.fields.owner, str)
assert asdict(owner.fields) == {"owner": owner.fields.owner}
assert get_board(request).page[0].fields.balance == 2**63 - 1
assert get_board(request).page[0].fields.tax is None
assert all(v is None for v in asdict(get_flags(request).page[0].fields).values())
assert get_flags(lambda m, p: request(m, p, identity="staff")).page[0].fields.type is True
refusal = get_owners(lambda m, p: request(m, p, identity="unknown"))
assert refusal.kind == "problem" and refusal.problem.status == 401
assert refusal.problem.code == "UNAUTHENTICATED" and not refusal.problem.retryable
for body in ("{", '[{"id":"id","fields":{"owner":false}}]', '[{"id":"id","fields":{}}]'):
    assert get_owners(lambda m, p: Response(200, body, page.etag)).kind == "decode"

try:
    post_flags_input(True, 1)
    raise AssertionError("input order is not a contract")
except TypeError:
    pass

from client import post_edit, post_edit_input, nested_post_edit_input__detail

edit = post_edit_input(enabled=True, revision=4, detail=nested_post_edit_input__detail(mro="hello"))
edited = post_edit(request, edit)
assert edited.ok and edited.value.detail.mro == "hello"
assert edited.value.detail.count == 0 and edited.value.detail.note is None
assert post_edit(request, post_edit_input(enabled=True, revision=4, detail=nested_post_edit_input__detail(mro="hi", note="n"))).value.detail.note == "n"
try:
    post_edit(request, edit, if_match=page.etag)
    raise AssertionError("unconditional action exposed If-Match")
except TypeError:
    pass

flag = post_flags_input(enabled=True, revision=2**32 - 1)
tag = get_flags(request).etag
for bad_tag in ('W/"weak"', 'bare', '"a"b"', '"line\n"', '*'):
    assert post_flags(lambda *_: 1 / 0, flag, if_match=bad_tag).kind == "decode"
    assert get_flags(lambda *_: Response(200, '[]', bad_tag)).kind == "decode"
written = post_flags(request, flag, idempotency_key="flag", if_match=tag)
assert written.outcome == "Executed" and written.value == post_flags_output(True, 2**32 - 1)
assert asdict(get_flags(request).page[0].fields)["key_636c617373"] is True
replay = post_flags(request, flag, idempotency_key="flag", if_match=tag)
assert replay.outcome == "Replayed" and replay.route == "/flags" and replay.committed
assert not hasattr(replay, "value")
conflict = post_flags(request, post_flags_input(enabled=False, revision=0), idempotency_key="flag", if_match=tag)
assert conflict.kind == "problem" and conflict.problem.status == 409 and conflict.problem.code == "KEY_CONFLICT"
stale = post_flags(request, flag, if_match=tag)
assert stale.kind == "problem" and stale.problem.status == 412
denied = post_flags(lambda *args: request(*args, identity="unknown"), flag)
assert denied.kind == "problem" and denied.problem.status == 401
for body in ("{", '{"outcome":"Executed","result":{"applied":true,"revision":true}}',
             '{"outcome":"Replayed","route":"/other","committed":true}'):
    assert post_flags(lambda *_: Response(200, body), flag).kind == "decode"
wide = post_wide(request, post_wide_input(signed=-(2**63), unsigned=2**64 - 1))
assert wide.outcome == "Executed" and asdict(wide.value) == {"signed": -(2**63), "unsigned": 2**64 - 1}
assert post_wide(request, post_wide_input(signed=0, unsigned=2**64)).kind == "decode"

from base64 import b64encode
from os import urandom
from client import (Delta, MediaResponse, UpToDate, Revoked, KeepAlive, Remove, Enter, Leave, Omitted, Reset, Update, Upsert, live_by_owner,
                    live_flags, media_file, post_change, post_change_input)


def media(method, path, body, headers):
    conn = HTTPConnection(environ["BANK"], timeout=5)
    conn.request(method, path, body, {**headers, "Authorization": "Bearer verified", "Connection": "close"})
    reply = conn.getresponse()
    result = MediaResponse(reply.status, reply.read(), dict(reply.getheaders()))
    conn.close()
    return result


missing = media_file.download(media)
assert missing.kind == "problem" and missing.problem.status == 404 and missing.problem.code == "NOT_FOUND"
assert live_flags.decode(json.dumps({"Answer": {k: v for k, v in asdict(missing.problem).items() if v is not None}})).problem == missing.problem
data = b"\x00\xff\r\n\x80"
assert media_file.upload(media, data).value == 204
download = media_file.download(media)
assert download.value.status == 200 and download.value.data == data
assert download.value.content_type == "application/octet-stream" and download.value.etag.startswith('"')
part = media_file.download(media, byte_range="bytes=1-2", if_range=download.value.etag)
assert part.value.status == 206 and part.value.data == data[1:3] and part.value.etag == download.value.etag
assert part.value.content_range == "bytes 1-2/5"
assert media_file.download(media, if_none_match=download.value.etag).value.status == 304
assert media_file.download(media, byte_range="bytes=10-").value.status == 416
assert media_file.download(media, if_match='"wrong"').problem.status == 412
assert media_file.download(lambda *_: MediaResponse(200, data, {})).kind == "decode"


assert media_file.download(media, byte_range="bytes=-2").value.data == data[-2:]
assert media_file.download(media, byte_range="bytes=2-30").value.data == data[2:]
assert media_file.download(media, byte_range="bytes=2-", if_range='"old"').value.status == 200
headers = {"Accept-Ranges": "bytes", "ETag": download.value.etag, "Content-Length": "2",
           "Content-Type": "application/octet-stream", "Content-Range": "bytes 2-3/5"}
wrong = lambda *_: MediaResponse(206, data[2:4], headers)
assert media_file.download(wrong, byte_range="bytes=1-2").kind == "decode"
assert media_file.download(wrong).kind == "decode"
for length in (5, 2**64):
    reply = lambda *_: MediaResponse(416, b"", {**headers, "Content-Range": f"bytes */{length}"})
    assert media_file.download(reply, byte_range="bytes=1-2").kind == "decode"
    assert media_file.download(reply, byte_range="bytes=18446744073709551615-").ok == (length == 5)

from client import Upload
for offset in (-1, 2**64):
    invalid = Upload("tok", offset)
    for operation in (media_file.append, media_file.finish):
        assert operation(lambda *_: 1 / 0, invalid, data).kind == "decode"

ticket = media_file.create(media).value
appended = media_file.append(media, ticket, bytes(65536)).value
assert appended.offset == 65536 and media_file.inspect(media, ticket.token).value == appended
for n in (0, appended.offset, appended.offset + 6):
    ack = lambda *_: MediaResponse(204, b"", {"Upload-Offset": str(n)})
    assert media_file.finish(ack, appended, data).kind == "decode"
    assert media_file.append(ack, appended, data).ok == (n == appended.offset)
assert media_file.append(media, appended, data).value == appended
assert media_file.finish(media, ticket, b"").problem.code == "UPLOAD_OFFSET"
assert media_file.finish(media, appended, data).value == 204


# Standard library adapter for a short masked text command and two text replies.
def listen(route, cursor=None, held=None):
    conn = HTTPConnection(environ["BANK"], timeout=5)
    conn.request("GET", route.endpoint, headers={
        "Authorization": "Bearer verified", "Connection": "Upgrade", "Upgrade": "websocket",
        "Sec-WebSocket-Key": b64encode(urandom(16)).decode(), "Sec-WebSocket-Version": "13"})
    assert conn.getresponse().status == 101
    body = route.subscribe(cursor).encode()
    mask = urandom(4)
    assert len(body) < 126
    conn.send(bytes([0x81, 128 + len(body)]) + mask + bytes(v ^ mask[i % 4] for i, v in enumerate(body)))
    stream = conn.sock.makefile("rb")
    conn.close()

    def receive():
        opcode, length = stream.read(2)
        assert opcode == 0x81 and length <= 126
        if length == 126:
            length = int.from_bytes(stream.read(2), "big")
        raw = stream.read(length).decode()
        if held:
            held.receive(raw)
        return route.decode(raw).value
    return receive


observed = []
held = live_flags.hold(lambda event: observed.append((event, held.page, held.cursor)))
buckets = live_by_owner.hold(lambda event: observed.append((event, buckets.page, buckets.cursor)))
flags = listen(live_flags, held=held)
reset = flags()
assert isinstance(reset, Reset) and reset.page[0].fields.type is None
assert asdict(reset.page[0].fields)["key_636c617373"] is True
resume = listen(live_flags, reset.cursor)
assert resume() == UpToDate(reset.cursor)
groups = listen(live_by_owner, held=buckets)
initial = groups()
assert isinstance(initial, Reset) and initial.page[0].key == owner.fields.owner
assert initial.page[0].sum == 2**63 - 1 and initial.page[0].count == 1
assert post_change(request, post_change_input(enabled=False)).outcome == "Executed"
update = flags()
assert isinstance(update, Delta) and update.cursor != reset.cursor
assert resume() == update
change, = update.changes
assert isinstance(change, Update) and change.id == reset.page[0].id
assert change.patch.type is Omitted.FIELD and asdict(change.patch)["key_636c617373"] is None
delta = groups()
assert isinstance(delta, Delta)
up, = delta.changes
assert isinstance(up, Upsert) and up.bucket.key == owner.fields.owner
assert up.bucket.sum == up.bucket.min == up.bucket.max == 2**63 - 2
assert held.cursor == update.cursor and held.page[0].fields.key_636c617373 is None
assert buckets.page == (up.bucket,)
assert get_owners(request).ok
assert flags() == Revoked() and groups() == Revoked()
assert len(observed) == 6
assert all(e.value == Revoked() and not page and cursor is None for e, page, cursor in observed[-2:])
assert live_flags.decode('"KeepAlive"').value == KeepAlive()
assert live_flags.decode('"Revoked"').value == Revoked()
order = live_flags.decode('{"Delta":{"cursor":"c","changes":[{"Leave":{"id":"x"}},{"Enter":{"at":0,"row":{"id":"x","fields":{"class":null,"type":true}}}}]}}')
assert order.value.changes[0] == Leave("x") and isinstance(order.value.changes[1], Enter)
assert live_by_owner.decode('{"Delta":{"cursor":"c","changes":[{"Remove":{"key":"x"}}]}}').value.changes == (Remove("x"),)
for raw in ('{', '"Quiet"', '{"Reset":{"cursor":"c","page":[{}]}}',
            '{"Delta":{"changes":[{"Update":{"id":"x","patch":{"balance":1}}}],"cursor":"c"}}',
            '{"Delta":{"changes":[{"Update":{"id":"x","patch":{"type":0}}}],"cursor":"c"}}'):
    assert live_flags.decode(raw).kind == "decode"
assert live_by_owner.decode('{"Reset":{"cursor":"c","page":[{"key":"x","count":-1,"sum":0,"min":null,"max":null}]}}').kind == "decode"

held = live_flags.hold(lambda _: None)
held.receive('{"Reset":{"cursor":"a","page":[{"id":"a","fields":{"class":true,"type":true}}]}}')
held.receive('{"Delta":{"cursor":"b","changes":[{"Update":{"id":"a","patch":{"class":null}}}]}}')
assert held.page[0].fields.type is True and held.page[0].fields.key_636c617373 is None
held.receive('{"Delta":{"cursor":"d","changes":[{"Leave":{"id":"a"}},{"Enter":{"at":0,"row":{"id":"a","fields":{"type":false,"class":true}}}}]}}')
assert len(held.page) == 1 and held.page[0].fields.type is False
held.receive('{"Reset":{"cursor":"c","page":[]}}')
assert held.page == () and held.cursor == "c"

from awkward import get_labels
key = 'x"\\\n]; raise Exception() #'
labels = get_labels(lambda *_: Response(200, json.dumps([{"id":"a","fields":{key:True,"mro":True,"__init__":False,"bool":-2147483648}}]), '"tag"'))
assert labels.ok and labels.page[0].fields.mro is True
assert list(asdict(labels.page[0].fields).values()) == [True, True, False, -2147483648]
