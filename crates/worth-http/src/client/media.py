from dataclasses import dataclass
import json
import re
from typing import Literal, Mapping, Protocol, TypeGuard

from .runtime import Decode, Failure, Refused, Result, Success, problem

_BINARY = "application/octet-stream"


def _binary(value: object) -> TypeGuard[bytes]:
    return isinstance(value, bytes)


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
    etag: str | None = None
    content_type: str | None = None
    content_range: str | None = None


@dataclass(frozen=True, slots=True)
class Upload:
    token: str
    offset: int

    def headers(self, operation: str) -> dict[str, str] | None:
        if type(self.offset) is not int or not 0 <= self.offset < 2**64:
            return None
        return {"Upload-Operation": operation, "Upload-Token": self.token,
                "Upload-Offset": str(self.offset), "Content-Type": _BINARY}


def _refusal(reply: MediaResponse) -> Failure:
    try:
        if 400 <= reply.status <= 599 and reply.header("Content-Type") == "application/problem+json":
            v = json.loads(reply.body.decode("utf-8"))
            return Refused(problem(v, reply.status))
    except (KeyError, ValueError, RecursionError):
        pass
    return Decode()


def _offset(reply: MediaResponse, token: str, status: int) -> Result[Upload]:
    if reply.status != status:
        return _refusal(reply)
    n = reply.header("Upload-Offset")
    if (reply.body != b"" or not re.fullmatch("[A-Za-z0-9_-]+", token) or
            not re.fullmatch("[0-9]{1,20}", n) or int(n) >= 2**64 or (status == 201 and n != "0")):
        return Decode()
    return Success(Upload(token, int(n)))


def _interval(value: str, length: int) -> str | None:
    match = re.fullmatch(r"bytes=\s*([0-9]*)-([0-9]*)\s*", value, re.IGNORECASE)
    if not match or not length or not (match[1] or match[2]):
        return None
    last = length - 1
    # The server saturates oversized range endpoints.
    def number(s: str) -> int:
        digits = s.lstrip("0")
        return 2**64 - 1 if len(digits) > 20 else int(digits or "0")
    first, end = number(match[1]), number(match[2])
    start = first if match[1] else max(0, length - end)
    stop = min(last, end) if match[1] and match[2] else last
    return f"bytes {start}-{stop}/{length}" if start <= stop else None


def _matches(tags: str | None, tag: str, weak: bool = False) -> bool:
    return tags == "*" or any((t.strip().removeprefix("W/") if weak else t.strip()) == tag
                              for t in (tags or "").split(","))


@dataclass(frozen=True, slots=True)
class MediaRoute:
    path: str
    field: str

    def create(self, send: MediaAdapter) -> Result[Upload]:
        reply = send("POST", self.path, b"", {"Upload-Operation": "create"})
        return _offset(reply, reply.header("Upload-Token"), 201)

    def inspect(self, send: MediaAdapter, token: str) -> Result[Upload]:
        return _offset(send("GET", self.path, None, {"Upload-Token": token}), token, 204)

    def append(self, send: MediaAdapter, upload: Upload, data: bytes) -> Result[Upload]:
        headers = upload.headers("append")
        if headers is None:
            return Decode()
        result = _offset(send("POST", self.path, data, headers), upload.token, 204)
        if result.ok is True and not upload.offset <= result.value.offset <= upload.offset + len(data):
            return Decode()
        return result

    def finish(self, send: MediaAdapter, upload: Upload, data: bytes) -> Result[int]:
        headers = upload.headers("finish")
        if headers is None:
            return Decode()
        reply = send("POST", self.path, data, headers)
        if reply.status == 204 and reply.body == b"" and all(k.lower() != "upload-offset" for k in reply.headers):
            return Success(204)
        return _refusal(reply)

    def upload(self, send: MediaAdapter, data: bytes) -> Result[int]:
        if not _binary(data):
            return Decode()
        start = self.create(send)
        if start.ok is False:
            return start
        return self.finish(send, start.value, data)

    def download(self, send: MediaAdapter, *, if_match: str | None = None, if_none_match: str | None = None,
                 byte_range: str | None = None, if_range: str | None = None) -> Result[Download]:
        options = {"If-Match": if_match, "If-None-Match": if_none_match, "Range": byte_range, "If-Range": if_range}
        reply = send("GET", self.path, None, {k: v for k, v in options.items() if v is not None})
        status, data, header = reply.status, reply.body, reply.header
        if status not in (200, 206, 304, 416):
            return _refusal(reply)
        if not _binary(data) or header("Accept-Ranges") != "bytes":
            return Decode()
        span = header("Content-Range")
        if status == 416:
            length = re.fullmatch(r"bytes [*]/([0-9]{1,20})", span)
            if (data or not length or int(length[1]) >= 2**64 or byte_range is None
                    or _interval(byte_range, int(length[1])) or if_none_match == "*"):
                return Decode()
            return Success(Download(status, data, content_range=span))
        tag = header("ETag")
        if (not re.fullmatch(r'"[A-Za-z0-9_-]{43}"', tag)
                or (if_match is not None and not _matches(if_match, tag))
                or _matches(if_none_match, tag, True) != (status == 304)):
            return Decode()
        if status == 304:
            return Decode() if data or span else Success(Download(status, data, tag))
        if header("Content-Type") != _BINARY or header("Content-Length") != str(len(data)):
            return Decode()
        if byte_range is not None and if_range in (None, tag):
            match = re.fullmatch(r"bytes ([0-9]{1,20})-([0-9]{1,20})/([0-9]{1,20})", span)
            if (status != 206 or not match or not data or int(match[3]) >= 2**64
                    or _interval(byte_range, int(match[3])) != span
                    or int(match[2]) - int(match[1]) + 1 != len(data)):
                return Decode()
        elif status != 200 or span:
            return Decode()
        return Success(Download(status, data, tag, _BINARY, span or None))
