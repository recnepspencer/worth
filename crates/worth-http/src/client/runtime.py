from dataclasses import dataclass
import json
import re
from enum import Enum
from typing import Callable, Generic, Literal, Protocol, TypeGuard, TypeVar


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


T = TypeVar("T")


class Omitted(Enum):
    FIELD = 0


@dataclass(frozen=True, slots=True)
class Success(Generic[T]):
    value: T
    ok: Literal[True] = True


@dataclass(frozen=True, slots=True)
class Page(Generic[T]):
    page: T
    etag: str
    ok: Literal[True] = True


@dataclass(frozen=True, slots=True)
class Refused:
    problem: Problem
    ok: Literal[False] = False
    kind: Literal["problem"] = "problem"


@dataclass(frozen=True, slots=True)
class Decode:
    ok: Literal[False] = False
    kind: Literal["decode"] = "decode"


@dataclass(frozen=True, slots=True)
class Executed(Generic[T]):
    value: T
    ok: Literal[True] = True
    outcome: Literal["Executed"] = "Executed"


@dataclass(frozen=True, slots=True)
class Replayed:
    route: str
    ok: Literal[True] = True
    committed: Literal[True] = True
    outcome: Literal["Replayed"] = "Replayed"


Failure = Refused | Decode
ClientResult = Page[T] | Failure
ActionResult = Executed[T] | Replayed | Failure
Result = Success[T] | Failure


def strong_tag(tag: object) -> bool:
    return isinstance(tag, str) and re.fullmatch(r'"[!#-~]+"', tag) is not None


# JSON object keys are always strings. Keep values opaque until the
# selected field decoder has validated each of them.
def is_record(v: object) -> TypeGuard[dict[str, object]]:
    return isinstance(v, dict)


def is_array(v: object) -> TypeGuard[list[object]]:
    return isinstance(v, list)


def record(v: object, keys: tuple[str, ...]) -> dict[str, object]:
    if not is_record(v) or v.keys() != set(keys):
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
    if not is_record(v) or integer(v["status"]) != status:
        raise ValueError
    return Problem(text(v["type"]), text(v["title"]), status,
                   text(v["code"]), text(v["kind"]), boolean(v["retryable"]),
                   text(v["fix_hint"]), text(v["gate_reason"]) if "gate_reason" in v else None)


def get(request: RequestAdapter, path: str, row: Callable[[object], T]) -> ClientResult[list[T]]:
    response = request("GET", path)
    try:
        v: object = json.loads(response.body)
        if response.status == 200:
            if not is_array(v) or not strong_tag(response.etag):
                raise ValueError
            return Page([row(item) for item in v], text(response.etag))
        return Refused(problem(v, response.status))
    except (KeyError, ValueError, RecursionError):
        return Decode()


def post(request: ActionAdapter, path: str, data: dict[str, object], output: Callable[[object], T],
         idempotency_key: str | None, if_match: str | None) -> ActionResult[T]:
    headers = {"Content-Type": "application/json"}
    if idempotency_key is not None:
        headers["Idempotency-Key"] = idempotency_key
    if if_match is not None:
        if not strong_tag(if_match):
            return Decode()
        headers["If-Match"] = if_match
    response = request("POST", path, json.dumps(data), headers)
    try:
        value: object = json.loads(response.body)
        if response.status != 200:
            return Refused(problem(value, response.status))
        if not is_record(value):
            raise ValueError
        if value["outcome"] == "Executed" and len(value) == 2:
            return Executed(output(value["result"]))
        if (value["outcome"] == "Replayed" and len(value) == 3 and
                value["committed"] is True and value["route"] == path):
            return Replayed(path)
        raise ValueError
    except (KeyError, ValueError, RecursionError):
        return Decode()
