from dataclasses import asdict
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
assert len(page.value) == 1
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
for body in ("{", '[{"id":"id","fields":{"owner":false}}]', '[{"id":"id","fields":{}}]'):
    assert get_owners(lambda m, p: Response(200, body, page.etag)).error == "decode"

flag = post_flags_input(True, 2**32 - 1)
tag = get_flags(request).etag
written = post_flags(request, flag, idempotency_key="flag", if_match=tag)
assert written.outcome == "Executed" and written.value == post_flags_output(True, 2**32 - 1)
assert asdict(get_flags(request).value[0].fields)["_key_636c617373"] is True
replay = post_flags(request, flag, idempotency_key="flag", if_match=tag)
assert replay.outcome == "Replayed" and replay.route == "/flags" and replay.committed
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
