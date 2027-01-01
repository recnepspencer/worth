from dataclasses import dataclass
import json
from urllib.parse import urlencode
from typing import Callable, Generic, Literal, Protocol, TypeVar


@dataclass(frozen=True, slots=True)
class Response:
    status: int
    body: str
    etag: str | None = None


class RequestAdapter(Protocol):
    def __call__(self, method: Literal["GET"], path: str, /) -> Response: ...


class ActionAdapter(Protocol):
    def __call__(self, method: Literal["POST"], path: str, body: str,
                 headers: dict[str, str], /) -> Response: ...


@dataclass(frozen=True, slots=True)
class Problem:
    type: str
    title: str
    status: int
    code: str
    kind: str
    retryable: bool
    fix_hint: str
    gate_reason: str | None = None
    gate_subject: str | None = None


T = TypeVar("T")


@dataclass(frozen=True, slots=True)
class ClientResult(Generic[T]):
    value: T | None = None
    next_cursor: str | None = None
    etag: str | None = None
    problem: Problem | None = None
    error: Literal["problem", "decode"] | None = None


@dataclass(frozen=True, slots=True)
class ActionResult(Generic[T]):
    outcome: Literal["Executed", "Replayed"] | None = None
    value: T | None = None
    route: str | None = None
    replayed: bool = False
    committed: bool | None = None
    problem: Problem | None = None
    error: Literal["problem", "decode"] | None = None


def record(v: object, keys: tuple[str, ...]) -> dict[str, object]:
    if not isinstance(v, dict) or v.keys() != set(keys):
        raise ValueError
    return v


def text(v: object) -> str:
    if not isinstance(v, str):
        raise ValueError
    return v


def boolean(v: object) -> bool:
    if not isinstance(v, bool):
        raise ValueError
    return v


def integer(v: object, unsigned: bool = False, bits: int = 64) -> int:
    low, high = (0, 1 << bits) if unsigned else (-(1 << (bits - 1)), 1 << (bits - 1))
    if type(v) is not int or not low <= v < high:
        raise ValueError
    return v


def problem(v: object, status: int) -> Problem:
    if not isinstance(v, dict) or integer(v["status"]) != status:
        raise ValueError
    return Problem(text(v["type"]), text(v["title"]), status,
                   text(v["code"]), text(v["kind"]), boolean(v["retryable"]),
                   text(v["fix_hint"]), text(v["gate_reason"]) if "gate_reason" in v else None,
                   text(v["gate_subject"]) if "gate_subject" in v else None)


def get(request: RequestAdapter, path: str, row: Callable[[object], T],
        cursor: str | None, limit: int | None) -> ClientResult[list[T]]:
    args = {k: v for k, v in (("cursor", cursor), ("limit", limit)) if v is not None}
    if args:
        path += "?" + urlencode(args)
    response = request("GET", path)
    try:
        v: object = json.loads(response.body)
        if response.status == 200:
            page = record(v, ("rows", "next_cursor"))
            rows, after = page["rows"], page["next_cursor"]
            if not isinstance(rows, list):
                raise ValueError
            return ClientResult(value=[row(item) for item in rows], etag=text(response.etag),
                                next_cursor=None if after is None else text(after))
        return ClientResult(problem=problem(v, response.status), error="problem")
    except (KeyError, ValueError, RecursionError):
        return ClientResult(error="decode")


def post(request: ActionAdapter, path: str, data: dict[str, object], output: Callable[[object], T],
         idempotency_key: str | None, if_match: str | None) -> ActionResult[T]:
    headers = {"Content-Type": "application/json"}
    if idempotency_key is not None:
        headers["Idempotency-Key"] = idempotency_key
    if if_match is not None:
        headers["If-Match"] = if_match
    response = request("POST", path, json.dumps(data), headers)
    try:
        value: object = json.loads(response.body)
        if response.status != 200:
            return ActionResult(problem=problem(value, response.status), error="problem")
        if not isinstance(value, dict):
            raise ValueError
        if value["outcome"] == "Executed" and len(value) == 2:
            return ActionResult(outcome="Executed", value=output(value["result"]))
        if (value["outcome"] == "Replayed" and len(value) == 4 and value["replayed"] is True and
                value["committed"] is True and value["route"] == path):
            return ActionResult(outcome="Replayed", replayed=True, committed=True, route=path)
        raise ValueError
    except (KeyError, ValueError, RecursionError):
        return ActionResult(error="decode")
