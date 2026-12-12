"""Structural evidence of retained work in the choke audit source model."""
from collections import defaultdict
from dataclasses import dataclass
import re

# A stored time or several flags plus the code deciding when to work.
# A transport offset, a clock sample or a wire enum alone is not a scheduler.
TIMER = re.compile(r"(?:due|deadline|timeout|until|retry_at|retry_after|backoff|next_(?:retry|poll|wake|attempt)"
                   r"|(?:poll|wake|attempt|run|dispatch)_at)(?:_\w+)?")
CLOCK = {"now", "clock", "elapsed", "tick", "advance_clock", "time", "unix_micros"}
WORK = {"poll", "pump", "retry", "tick", "step", "schedule", "reschedule", "dispatch",
        "run_due", "send", "start", "launch", "enqueue", "evaluate", "refresh", "rearm"}
WAIT = {"sleep", "sleep_until", "wait_timeout", "recv_timeout", "poll_status", "park_timeout"}
PENDING = {"Pending", "Waiting", "InFlight", "Running", "Claimed", "Queued", "Retrying",
           "Scheduled", "Armed", "Active", "Busy", "Sending", "Working"}
TERMINAL = {"Ready", "Done", "Failed", "Retry", "Backoff", "Complete", "Completed",
            "Succeeded", "Cancelled", "Settled", "Superseded", "Delivered", "Idle", "Finished"}


def retained_machines(ws):
    """Find phase enums retained by another type, including inside a map."""
    fields = defaultdict(set)
    for u in ws.units:
        # TypeDef.fields can stop at an inner generic comma. Keep the whole
        # declaration so the value in BTreeMap<Key, State> is visible too.
        lines = defaultdict(set)
        for kind, value, line in u.src.tokens:
            if kind == "id":
                lines[line].add(value)
        for t in u.src.types:
            if t.kind == "struct":
                for line in range(t.line, t.end_line + 1):
                    fields[u.crate].update(lines[line])
    for u, t in ws.types():
        if t.kind == "enum" and t.name in fields[u.crate]:
            variants = {name for name, _, _ in t.fields}
            if variants & PENDING and variants & TERMINAL:
                yield u.crate, t.name


# These operations alone neither start work nor issue an answer.
PASSIVE = CLOCK | {"wake", "wake_by_ref", "Some", "Ok", "Err", "TimedOut", "Expired",
                   "is_some", "is_none", "is_some_and", "as_ref", "matches", "into", "from"}
PHYSICAL_IO = {"write", "read", "flush", "try_read", "try_write", "new"}
ORDER = {"<", ">", "<=", ">="}


def field_shapes(ws):
    enums = defaultdict(set)
    for u, t in ws.types():
        if t.kind == "enum":
            enums[u.crate].add(t.name)
    shapes = defaultdict(list)
    for u, t in ws.types():
        if t.kind != "struct":
            continue
        flags, times, numbers, phases = set(), set(), set(), set()
        for name, _, ty in t.fields:
            types = set(re.findall(r"\w+", ty))
            if types & enums[u.crate]:
                phases.add(name)
            if types & {"bool", "AtomicBool"}:
                flags.add(name)
            if TIMER.fullmatch(name) or types & {"Instant", "Timestamp", "Tick"}:
                times.add(name)
            if types & {"i64", "u64", "i32", "u32"}:
                numbers.add(name)
        if times or numbers or phases or len(flags) >= 2:
            shapes[u.crate, t.name].append((flags, times, numbers, phases))
    return shapes


def field_use(tokens, f):
    """Fields read, advanced and compared, including Option predicates."""
    reads, writes, compared = set(), set(), set()
    start, end = f.span
    for i in range(start + 1, end):
        if tokens[i - 1][1] != "." or tokens[i + 1][1] == "(":
            continue
        name, after = tokens[i][1], tokens[i + 1][1]
        if after != "=":
            reads.add(name)
        if after in {"=", "+=", "-="}:
            writes.add(name)
        if after in ORDER or (i >= start + 3 and tokens[i - 3][1] in ORDER):
            compared.add(name)
        if after == "." and i + 2 < end and tokens[i + 2][1] == "is_some_and":
            if any(c.index == i + 2 and any(ORDER.intersection(a) for a in c.args) for c in f.calls):
                compared.add(name)
    return reads, writes, compared


def local_wait(f, calls):
    # A pending request with its own timed response path, even without a loop.
    if "recv_timeout" in calls and "Some" in calls and "None" in f.idents:
        return True
    if not f.idents & {"loop", "while", "for"}:
        return False
    if calls & WAIT:
        return True
    # mio::Poll::poll(events, timeout) with a locally computed deadline.
    return ("poll" in calls and any(len(c.args) >= 2 for c in f.calls if c.name == "poll")
            and (f.idents & (CLOCK | {"Duration", "Instant", "Timestamp", "Tick"})
                 or any(TIMER.fullmatch(n) for n in f.idents)))


@dataclass
class Decision:
    site: tuple[str, int]
    calls: set[str]
    flags: set[str]
    phases: set[str]
    updates: set[str]
    checked: set[str]
    writes: set[str]
    conditional: bool


def transition_sites(ws):
    """Join decisions and updates by crate, owning or parameter type, and field."""
    shapes = field_shapes(ws)
    uses = defaultdict(list)
    for u, f in ws.fns():
        calls = {c.name for c in f.calls}
        site = u.rel, f.line
        if local_wait(f, calls):
            yield site
        keys = [(u.crate, ty) for ty in f.sig | {f.owner} if (u.crate, ty) in shapes]
        if not keys or f.span[1] >= len(u.src.tokens):
            continue
        if u.rel == "crates/worth-signal/src/graph/obligation/record.rs" and f.owner == "Record":
            continue
        reads, writes, compared = field_use(u.src.tokens, f)
        clock = (f.idents | f.sig) & CLOCK or f.sig & {"Instant", "Timestamp", "Tick"}
        for key in keys:
            for flags, times, numbers, phases in shapes[key]:
                fields = reads | writes
                checked = compared & (times | numbers) if clock else set()
                # A timeout can fence one physical operation. An unrelated
                # refusal must not hide a renewal or a second operation.
                active = calls - PASSIVE
                if f.idents & {"TimedOut", "Expired"}:
                    active -= PHYSICAL_IO
                if checked and not checked & writes and calls and not active:
                    checked = set()
                if checked & writes or checked & times and active or checked and calls & WORK:
                    yield site
                if fields & times and (calls & (WORK | WAIT) or f.name in WORK and active):
                    yield site
                if fields & (flags | times | phases | numbers) or f.name in WORK:
                    decision = Decision(site, calls, fields & flags, reads & phases, writes & phases,
                                        checked, writes, bool(f.idents & {"if", "match"}))
                    uses[key].append((f.name, decision))
    for methods in uses.values():
        yield from retained_decisions(methods)


def retained_decisions(methods):
    pump = any(name in {"poll", "retry", "pump", "tick"} for name, _ in methods)
    flags, advanced, gated, timers = set(), set(), set(), set()
    actions = WORK - {"step", "start", "schedule"}
    writers = {name for name, d in methods if d.updates and d.calls & actions}
    drivers = {"poll", "pump", "tick", "retry", "dispatch", "enqueue"}
    for name, d in methods:
        flags.update(d.flags)
        advanced.update(d.updates)
        if d.conditional and (d.calls & (actions | writers) or name in drivers):
            gated.update(d.phases)
        if d.calls - PASSIVE or pump:
            timers.update(d.checked)
    for name, d in methods:
        if d.updates & gated or d.phases & advanced and d.conditional and (
                d.calls & (actions | writers) or name in drivers):
            yield d.site
        elif d.writes & timers or d.checked and pump:
            yield d.site
        elif len(flags) >= 2 and d.flags and (
                d.calls & WORK or name in {"poll", "pump", "tick", "retry"} or
                d.conditional and "take" in d.calls):
            yield d.site
