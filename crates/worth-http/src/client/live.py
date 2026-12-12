from dataclasses import dataclass
from enum import Enum
import json
from typing import Callable, ClassVar, Generic, TypeVar

from .runtime import ClientResult, integer, problem, record, text

T = TypeVar("T")
D = TypeVar("D")
K = TypeVar("K")
P = TypeVar("P")


class Omitted(Enum):
    FIELD = 0


@dataclass(frozen=True, slots=True)
class Reset(Generic[T]):
    page: tuple[T, ...]
    cursor: str


@dataclass(frozen=True, slots=True)
class Delta(Generic[D]):
    changes: tuple[D, ...]
    cursor: str


@dataclass(frozen=True, slots=True)
class UpToDate:
    cursor: str


@dataclass(frozen=True, slots=True)
class Revoked:
    pass


@dataclass(frozen=True, slots=True)
class KeepAlive:
    pass


@dataclass(frozen=True, slots=True)
class Enter(Generic[T]):
    at: int
    row: T


@dataclass(frozen=True, slots=True)
class Leave:
    id: str


@dataclass(frozen=True, slots=True)
class Update(Generic[P]):
    id: str
    patch: P


@dataclass(frozen=True, slots=True)
class Bucket(Generic[K]):
    key: K
    count: int
    sum: int
    min: int | None
    max: int | None


@dataclass(frozen=True, slots=True)
class Upsert(Generic[K]):
    bucket: Bucket[K]


@dataclass(frozen=True, slots=True)
class Remove(Generic[K]):
    key: K


def _tag(v: object) -> tuple[str, object]:
    if not isinstance(v, dict) or len(v) != 1:
        raise ValueError
    return next(iter(v.items()))


@dataclass(frozen=True, slots=True)
class LiveRoute(Generic[T, D]):
    path: str
    _item: Callable[[object], T]
    _change: Callable[[object], D]
    endpoint: ClassVar[str] = "/ws"
    unsubscribe: ClassVar[str] = '"Unsubscribe"'
    keep_alive: ClassVar[str] = '"KeepAlive"'

    def subscribe(self, cursor: str | None = None) -> str:
        params = {"path": self.path, "params": None}
        if cursor is None:
            return json.dumps({"Subscribe": params})
        return json.dumps({"Resume": {**params, "cursor": text(cursor)}})

    def decode(self, raw: str) -> ClientResult[Reset[T] | Delta[D] | UpToDate | Revoked | KeepAlive]:
        try:
            v = json.loads(text(raw))
            if v == "Revoked":
                return ClientResult(value=Revoked())
            if v == "KeepAlive":
                return ClientResult(value=KeepAlive())
            tag, body = _tag(v)
            if tag == "Answer" and isinstance(body, dict):
                status = integer(body["status"])
                if 400 <= status <= 599:
                    return ClientResult(problem=problem(body, status), error="problem")
            if tag == "UpToDate":
                return ClientResult(value=UpToDate(text(record(body, ("cursor",))["cursor"])))
            if tag == "Reset":
                data = record(body, ("page", "cursor"))
                page = data["page"]
                if isinstance(page, list):
                    return ClientResult(value=Reset(tuple(self._item(x) for x in page), text(data["cursor"])))
            if tag == "Delta":
                data = record(body, ("changes", "cursor"))
                changes = data["changes"]
                if isinstance(changes, list):
                    return ClientResult(value=Delta(tuple(self._change(x) for x in changes), text(data["cursor"])))
            raise ValueError
        except (KeyError, ValueError, RecursionError):
            return ClientResult(error="decode")


def page_route(path: str, row: Callable[[object], T],
               patch: Callable[[object], P]) -> LiveRoute[T, Enter[T] | Leave | Update[P]]:
    def change(v: object) -> Enter[T] | Leave | Update[P]:
        tag, body = _tag(v)
        if tag == "Enter":
            data = record(body, ("at", "row"))
            return Enter(integer(data["at"], True), row(data["row"]))
        if tag == "Leave":
            return Leave(text(record(body, ("id",))["id"]))
        if tag == "Update":
            data = record(body, ("id", "patch"))
            return Update(text(data["id"]), patch(data["patch"]))
        raise ValueError

    return LiveRoute(path, row, change)


def group_route(path: str, key: Callable[[object], K]) -> LiveRoute[Bucket[K], Upsert[K] | Remove[K]]:
    def bucket(v: object) -> Bucket[K]:
        data = record(v, ("key", "count", "sum", "min", "max"))
        return Bucket(key(data["key"]), integer(data["count"], True), integer(data["sum"]),
                      None if data["min"] is None else integer(data["min"]),
                      None if data["max"] is None else integer(data["max"]))

    def change(v: object) -> Upsert[K] | Remove[K]:
        tag, body = _tag(v)
        if tag == "Upsert":
            return Upsert(bucket(body))
        if tag == "Remove":
            return Remove(key(record(body, ("key",))["key"]))
        raise ValueError

    return LiveRoute(path, bucket, change)
