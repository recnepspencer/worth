from dataclasses import dataclass
import json
import re
from typing import Literal, Mapping, Protocol

from .runtime import ClientResult, integer, problem

_BINARY = "application/octet-stream"


@dataclass(frozen=True, slots=True)
class MediaResponse:
    status: int
    body: bytes
    headers: Mapping[str, str]

    def header(self, name: str) -> str:
        return next((v for k, v in self.headers.items() if k.lower() == name.lower()), "")


class MediaAdapter(Protocol):
    def __call__(self, method: Literal["GET", "POST"], path: str, body: bytes | None,
                 headers: dict[str, str], /) -> MediaResponse: ...


@dataclass(frozen=True, slots=True)
class Download:
    status: int
    data: bytes
    content_type: str | None = None
    content_range: str | None = None


@dataclass(frozen=True, slots=True)
class Upload:
    token: str
    offset: int

    def headers(self, operation: str) -> dict[str, str]:
        return {"Upload-Operation": operation, "Upload-Token": self.token,
                "Upload-Offset": str(integer(self.offset, True)), "Content-Type": _BINARY}


def _refusal(reply: MediaResponse) -> ClientResult:
    try:
        if 400 <= reply.status <= 599 and reply.header("Content-Type") == "application/problem+json":
            v = json.loads(reply.body.decode("utf-8"))
            return ClientResult(problem=problem(v, reply.status), error="problem")
    except (KeyError, ValueError, RecursionError):
        pass
    return ClientResult(error="decode")


def _offset(reply: MediaResponse, token: str, status: int) -> ClientResult[Upload]:
    if reply.status != status:
        return _refusal(reply)
    n = reply.header("Upload-Offset")
    if (reply.body != b"" or not re.fullmatch("[A-Za-z0-9_-]+", token) or
            not re.fullmatch("[0-9]{1,20}", n) or int(n) >= 2**64 or (status == 201 and n != "0")):
        return ClientResult(error="decode")
    return ClientResult(value=Upload(token, int(n)))


@dataclass(frozen=True, slots=True)
class MediaRoute:
    path: str
    field: str

    def create(self, send: MediaAdapter) -> ClientResult[Upload]:
        reply = send("POST", self.path, b"", {"Upload-Operation": "create"})
        return _offset(reply, reply.header("Upload-Token"), 201)

    def inspect(self, send: MediaAdapter, token: str) -> ClientResult[Upload]:
        return _offset(send("GET", self.path, None, {"Upload-Token": token}), token, 204)

    def append(self, send: MediaAdapter, upload: Upload, data: bytes) -> ClientResult[Upload]:
        return _offset(send("POST", self.path, data, upload.headers("append")), upload.token, 204)

    def finish(self, send: MediaAdapter, upload: Upload, data: bytes) -> ClientResult[int]:
        reply = send("POST", self.path, data, upload.headers("finish"))
        if reply.status == 204 and reply.body == b"":
            return ClientResult(value=204)
        return _refusal(reply)

    def upload(self, send: MediaAdapter, data: bytes) -> ClientResult[int]:
        if not isinstance(data, bytes):
            return ClientResult(error="decode")
        start = self.create(send)
        if start.value is None:
            return ClientResult(error=start.error, problem=start.problem)
        return self.finish(send, start.value, data)

    def download(self, send: MediaAdapter, *, if_match: str | None = None, if_none_match: str | None = None,
                 byte_range: str | None = None, if_range: str | None = None) -> ClientResult[Download]:
        options = {"If-Match": if_match, "If-None-Match": if_none_match, "Range": byte_range, "If-Range": if_range}
        reply = send("GET", self.path, None, {k: v for k, v in options.items() if v is not None})
        status, data, header = reply.status, reply.body, reply.header
        if status not in (200, 206, 304, 416):
            return _refusal(reply)
        if not isinstance(data, bytes) or header("Accept-Ranges") != "bytes":
            return ClientResult(error="decode")
        span = header("Content-Range")
        if status == 416:
            if data or not re.fullmatch(r"bytes [*]/[0-9]+", span):
                return ClientResult(error="decode")
            return ClientResult(value=Download(status, data, content_range=span))
        tag = header("ETag")
        if not re.fullmatch(r'"[A-Za-z0-9_-]{43}"', tag):
            return ClientResult(error="decode")
        if status == 304:
            if data:
                return ClientResult(error="decode")
            return ClientResult(value=Download(status, data), etag=tag)
        if header("Content-Type") != _BINARY or header("Content-Length") != str(len(data)):
            return ClientResult(error="decode")
        if status == 206:
            match = re.fullmatch(r"bytes ([0-9]{1,20})-([0-9]{1,20})/([0-9]{1,20})", span)
            if not match or not data or int(match[2]) >= int(match[3]) or int(match[2]) - int(match[1]) + 1 != len(data):
                return ClientResult(error="decode")
        return ClientResult(value=Download(status, data, _BINARY, span or None), etag=tag)
