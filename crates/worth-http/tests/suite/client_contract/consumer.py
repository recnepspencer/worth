from dataclasses import asdict
import json
from http.client import HTTPConnection
from os import environ

from client import (Response, get_board, get_flags, get_owners, post_flags,
                    post_flags_input, post_flags_output, post_wide, post_wide_input)


def request(method, path, body=None, headers=None, *, identity="verified"):
    conn = HTTPConnection(environ["BANK"], timeout=5)
    conn.request(method, path, body, {**(headers or {}), "Authorization": "Bearer " + identity, "Connection": "close"})
    reply = conn.getresponse()
    response = Response(reply.status, reply.read().decode(), reply.getheader("ETag"))
    conn.close()
    return response


page = get_owners(request)
assert page.etag.startswith('"') and page.etag.endswith('"')
assert len(page.value) == 1 and page.next_cursor is None
owner = page.value[0]
assert isinstance(owner.id, str) and isinstance(owner.fields.owner, str)
assert asdict(owner.fields) == {"owner": owner.fields.owner}
assert get_board(request).value[0].fields.balance == 2**63 - 1
assert get_board(request).value[0].fields.tax is None
assert all(v is None for v in asdict(get_flags(request).value[0].fields).values())
assert get_flags(lambda m, p: request(m, p, identity="staff")).value[0].fields.type is True
refusal = get_owners(lambda m, p: request(m, p, identity="unknown"))
assert refusal.error == "problem" and refusal.problem.status == 401
assert refusal.problem.code == "UNAUTHENTICATED" and not refusal.problem.retryable
for body in ("{", '{"rows":[{"id":"id","fields":{"owner":false}}],"next_cursor":null}', '{"rows":[{"id":"id","fields":{}}],"next_cursor":null}'):
    assert get_owners(lambda m, p: Response(200, body, page.etag)).error == "decode"

flag = post_flags_input(True, 2**32 - 1)
tag = get_flags(request).etag
written = post_flags(request, flag, idempotency_key="flag", if_match=tag)
assert written.outcome == "Executed" and written.value == post_flags_output(True, 2**32 - 1)
assert asdict(get_flags(request).value[0].fields)["_key_636c617373"] is True
replay = post_flags(request, flag, idempotency_key="flag", if_match=tag)
assert replay.outcome == "Replayed" and replay.route == "/flags" and replay.committed and replay.replayed
assert replay.value is None
conflict = post_flags(request, post_flags_input(False, 0), idempotency_key="flag", if_match=tag)
assert conflict.error == "problem" and conflict.problem.status == 409 and conflict.problem.code == "KEY_CONFLICT"
stale = post_flags(request, flag, if_match=tag)
assert stale.error == "problem" and stale.problem.status == 412
denied = post_flags(lambda *args: request(*args, identity="unknown"), flag)
assert denied.error == "problem" and denied.problem.status == 401
for body in ("{", '{"outcome":"Executed","result":{"applied":true,"revision":true}}',
             '{"outcome":"Replayed","route":"/other","committed":true}'):
    assert post_flags(lambda *_: Response(200, body), flag).error == "decode"
wide = post_wide(request, post_wide_input(-(2**63), 2**64 - 1))
assert wide.outcome == "Executed" and asdict(wide.value) == {"signed": -(2**63), "unsigned": 2**64 - 1}
assert post_wide(request, post_wide_input(0, 2**64)).error == "decode"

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
assert missing.error == "problem" and missing.problem.status == 404 and missing.problem.code == "NOT_AVAILABLE"
assert live_flags.decode(json.dumps({"Answer": {k: v for k, v in asdict(missing.problem).items() if v is not None}})).problem == missing.problem
data = b"\x00\xff\r\n\x80"
assert media_file.upload(media, data).value == 204
download = media_file.download(media)
assert download.value.status == 200 and download.value.data == data
assert download.value.content_type == "application/octet-stream" and download.etag.startswith('"')
part = media_file.download(media, byte_range="bytes=1-2", if_range=download.etag)
assert part.value.status == 206 and part.value.data == data[1:3] and part.etag == download.etag
assert part.value.content_range == "bytes 1-2/5"
assert media_file.download(media, if_none_match=download.etag).value.status == 304
assert media_file.download(media, byte_range="bytes=10-").value.status == 416
assert media_file.download(media, if_match='"wrong"').problem.status == 412
assert media_file.download(lambda *_: MediaResponse(200, data, {})).error == "decode"


ticket = media_file.create(media).value
appended = media_file.append(media, ticket, bytes(65536)).value
assert appended.offset == 65536 and media_file.inspect(media, ticket.token).value == appended
assert media_file.finish(media, ticket, data).problem.code == "UPLOAD_OFFSET"
assert media_file.finish(media, appended, data).value == 204


# Standard library adapter for a short masked text command and two text replies.
def listen(route, cursor=None):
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
        return route.decode(stream.read(length).decode()).value
    return receive


flags = listen(live_flags)
reset = flags()
assert isinstance(reset, Reset) and reset.page[0].fields.type is None
assert asdict(reset.page[0].fields)["_key_636c617373"] is True
resume = listen(live_flags, reset.cursor)
assert resume() == UpToDate(reset.cursor)
groups = listen(live_by_owner)
initial = groups()
assert isinstance(initial, Reset) and initial.page[0].key == owner.fields.owner
assert initial.page[0].sum == 2**63 - 1 and initial.page[0].count == 1
assert post_change(request, post_change_input(False)).outcome == "Executed"
update = flags()
assert isinstance(update, Delta) and update.cursor != reset.cursor
assert resume() == update
change, = update.changes
assert isinstance(change, Update) and change.id == reset.page[0].id
assert change.patch.type is Omitted.FIELD and asdict(change.patch)["_key_636c617373"] is None
delta = groups()
assert isinstance(delta, Delta)
up, = delta.changes
assert isinstance(up, Upsert) and up.bucket.key == owner.fields.owner
assert up.bucket.sum == up.bucket.min == up.bucket.max == 2**63 - 2
assert live_flags.decode('"KeepAlive"').value == KeepAlive()
assert live_flags.decode('"Revoked"').value == Revoked()
order = live_flags.decode('{"Delta":{"cursor":"c","changes":[{"Leave":{"id":"x"}},{"Enter":{"at":0,"row":{"id":"x","fields":{"class":null,"type":true}}}}]}}')
assert order.value.changes[0] == Leave("x") and isinstance(order.value.changes[1], Enter)
assert live_by_owner.decode('{"Delta":{"cursor":"c","changes":[{"Remove":{"key":"x"}}]}}').value.changes == (Remove("x"),)
for raw in ('{', '"Quiet"', '{"Reset":{"cursor":"c","page":[{}]}}',
            '{"Delta":{"changes":[{"Update":{"id":"x","patch":{"balance":1}}}],"cursor":"c"}}',
            '{"Delta":{"changes":[{"Update":{"id":"x","patch":{"type":0}}}],"cursor":"c"}}'):
    assert live_flags.decode(raw).error == "decode"
assert live_by_owner.decode('{"Reset":{"cursor":"c","page":[{"key":"x","count":-1,"sum":0,"min":null,"max":null}]}}').error == "decode"
