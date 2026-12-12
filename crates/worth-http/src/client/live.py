from dataclasses import dataclass
import json
from typing import Callable, ClassVar, Generic, TypeVar

from .runtime import Decode, Refused, Result, Success, integer, problem, record, text

T = TypeVar("T")
D = TypeVar("D")
K = TypeVar("K")
P = TypeVar("P")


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
    at: int
    bucket: Bucket[K]


@dataclass(frozen=True, slots=True)
class Remove(Generic[K]):
    key: K


def _tag(v: object) -> tuple[str, object]:
    if not isinstance(v, dict) or len(v) != 1:
        raise ValueError
    return next(iter(v.items()))


Event = Reset[T] | Delta[D] | UpToDate | Revoked | KeepAlive


class Subscription(Generic[T, D]):
    def __init__(self, route: "LiveRoute[T, D]", notify: Callable[[Result[Event[T, D]]], None]):
        self._route = route
        self._notify = notify
        self._closed = False
        self.page: tuple[T, ...] = ()
        self.cursor: str | None = None

    def close(self) -> None:
        self.page, self.cursor = (), None
        self._closed = True

    def receive(self, raw: str) -> None:
        if self._closed:
            return
        result = self._route.decode(raw)
        if result.ok is False or isinstance(result.value, Revoked):
            self.close()
        else:
            event = result.value
            try:
                if isinstance(event, Reset):
                    self.page, self.cursor = event.page, event.cursor
                elif isinstance(event, Delta):
                    if self.cursor is None:
                        raise ValueError
                    rows = list(self.page)
                    for change in event.changes:
                        self._route.apply(rows, change)
                    self.page, self.cursor = tuple(rows), event.cursor
                elif isinstance(event, UpToDate) and event.cursor != self.cursor:
                    raise ValueError
            except ValueError:
                self.close()
                result = Decode()
        self._notify(result)


@dataclass(frozen=True, slots=True)
class LiveRoute(Generic[T, D]):
    path: str
    _item: Callable[[object], T]
    _change: Callable[[object], D]
    apply: Callable[[list[T], D], None]
    endpoint: ClassVar[str] = "/ws"
    unsubscribe: ClassVar[str] = '"Unsubscribe"'
    keep_alive: ClassVar[str] = '"KeepAlive"'

    def hold(self, notify: Callable[[Result[Event[T, D]]], None]) -> Subscription[T, D]:
        return Subscription(self, notify)

    def subscribe(self, cursor: str | None = None) -> str:
        params = {"path": self.path, "params": None}
        if cursor is None:
            return json.dumps({"Subscribe": params})
        return json.dumps({"Resume": {**params, "cursor": text(cursor)}})

    def decode(self, raw: str) -> Result[Event[T, D]]:
        try:
            v = json.loads(text(raw))
            if v == "Revoked":
                return Success(Revoked())
            if v == "KeepAlive":
                return Success(KeepAlive())
            tag, body = _tag(v)
            if tag == "Answer" and isinstance(body, dict):
                status = integer(body["status"])
                if 400 <= status <= 599:
                    return Refused(problem(body, status))
            if tag == "UpToDate":
                return Success(UpToDate(text(record(body, ("cursor",))["cursor"])))
            if tag == "Reset":
                data = record(body, ("page", "cursor"))
                page = data["page"]
                if isinstance(page, list):
                    return Success(Reset(tuple(self._item(x) for x in page), text(data["cursor"])))
            if tag == "Delta":
                data = record(body, ("changes", "cursor"))
                changes = data["changes"]
                if isinstance(changes, list):
                    return Success(Delta(tuple(self._change(x) for x in changes), text(data["cursor"])))
            raise ValueError
        except (KeyError, ValueError, RecursionError):
            return Decode()


def page_route(path: str, row: Callable[[object], T],
               patch: Callable[[object], P], identity: Callable[[T], str],
               update: Callable[[T, P], T]) -> LiveRoute[T, Enter[T] | Leave | Update[P]]:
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

    def apply(page: list[T], delta: Enter[T] | Leave | Update[P]) -> None:
        if isinstance(delta, Enter):
            if delta.at > len(page):
                raise ValueError
            page.insert(delta.at, delta.row)
            return
        for index, held in enumerate(page):
            if identity(held) == delta.id:
                if isinstance(delta, Leave):
                    del page[index]
                else:
                    page[index] = update(held, delta.patch)
                return
        raise ValueError

    return LiveRoute(path, row, change, apply)


def group_route(path: str, key: Callable[[object], K]) -> LiveRoute[Bucket[K], Upsert[K] | Remove[K]]:
    def bucket(v: object) -> Bucket[K]:
        data = record(v, ("key", "count", "sum", "min", "max"))
        return Bucket(key(data["key"]), integer(data["count"], True), integer(data["sum"]),
                      None if data["min"] is None else integer(data["min"]),
                      None if data["max"] is None else integer(data["max"]))

    def change(v: object) -> Upsert[K] | Remove[K]:
        tag, body = _tag(v)
        if tag == "Upsert":
            data = record(body, ("at", "bucket"))
            return Upsert(integer(data["at"], True), bucket(data["bucket"]))
        if tag == "Remove":
            return Remove(key(record(body, ("key",))["key"]))
        raise ValueError

    def apply(page: list[Bucket[K]], delta: Upsert[K] | Remove[K]) -> None:
        if isinstance(delta, Remove):
            for index, held in enumerate(page):
                if held.key == delta.key:
                    del page[index]
                    return
            raise ValueError
        if delta.at > len(page):
            raise ValueError
        if delta.at < len(page) and page[delta.at].key == delta.bucket.key:
            page[delta.at] = delta.bucket
        else:
            page.insert(delta.at, delta.bucket)

    return LiveRoute(path, bucket, change, apply)
