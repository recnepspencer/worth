from dataclasses import dataclass
import json
from typing import Callable, Generic, Literal, Protocol, TypeVar


@dataclass(frozen=True, slots=True)
class Response:
    status: int
    body: str
    etag: str | None = None


class RequestAdapter(Protocol):
    def __call__(self, method: Literal["GET"], path: str, /) -> Response: ...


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


@dataclass(frozen=True, slots=True)
class ClientResult(Generic[T]):
    value: T | None = None
    etag: str | None = None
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


def integer(v: object, unsigned: bool = False) -> int:
    low, high = (0, 1 << 64) if unsigned else (-(1 << 63), 1 << 63)
    if type(v) is not int or not low <= v < high:
        raise ValueError
    return v


def get(request: RequestAdapter, path: str, row: Callable[[object], T]) -> ClientResult[list[T]]:
    response = request("GET", path)
    try:
        v: object = json.loads(response.body)
        if response.status == 200:
            if not isinstance(v, list):
                raise ValueError
            return ClientResult(value=[row(item) for item in v], etag=text(response.etag))
        if not isinstance(v, dict) or integer(v["status"]) != response.status:
            raise ValueError
        problem = Problem(text(v["type"]), text(v["title"]), response.status,
                          text(v["code"]), text(v["kind"]), boolean(v["retryable"]),
                          text(v["fix_hint"]), text(v["gate_reason"]) if "gate_reason" in v else None)
        return ClientResult(problem=problem, error="problem")
    except (KeyError, ValueError, RecursionError):
        return ClientResult(error="decode")
