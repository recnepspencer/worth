from dataclasses import asdict
from http.client import HTTPConnection
from os import environ

from client import Response, get_board, get_flags, get_owners


def request(method, path, identity="verified"):
    conn = HTTPConnection(environ["BANK"], timeout=5)
    conn.request(method, path, headers={"Authorization": "Bearer " + identity, "Connection": "close"})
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
assert get_flags(lambda m, p: request(m, p, "staff")).value[0].fields.type is True
refusal = get_owners(lambda m, p: request(m, p, "unknown"))
assert refusal.error == "problem" and refusal.problem.status == 401
assert refusal.problem.code == "UNAUTHENTICATED" and not refusal.problem.retryable
for body in ("{", '[{"id":"id","fields":{"owner":false}}]', '[{"id":"id","fields":{}}]'):
    assert get_owners(lambda m, p: Response(200, body, page.etag)).error == "decode"
