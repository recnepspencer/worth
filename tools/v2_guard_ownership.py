"""Freeze existing lifecycle owners and reject new independent schedulers.

Use the same item extractor as choke_audit. No Rust type resolution or macro
expansion: the source checks supplement the ownership review and rustc seals.
"""
from __future__ import annotations

from collections import Counter, defaultdict
from hashlib import sha256
from pathlib import Path
import re
import subprocess
import sys

sys.path.insert(0, str(Path(__file__).resolve().parent / "choke_audit"))
from lexer import matching  # noqa: E402
from workspace import load  # noqa: E402

BASE = "tools/v2_guard_ownership.txt"
# These are references, not file exemptions. Include imports, method values,
# impls, declarations, variant uses and calls (including turbofish).
FROZEN = set("""
EffectState EffectRetry EffectPosture EffectDue EffectDead EffectFlight EffectWait
AdmittedDriver KeyedOutcome KeyedReceiptRow RetentionRow KeyedRun KeyedRuns EffectRecord
SchedulePosture PostureWatch PostureWakes ReconciliationWatch WatchIndex
ReportStatus ObservedValue ReportConnection LeaseState LeaseExpiries
ArchiveState ArchiveStatus FlightState SharedPage DirtySignal WorthNetDaemon
RollbackState CampaignStatus VoterStatus DrainStatus
Subscription Keyed Pacer LiveCursor Watches LiveReport LiveStreamController ImmediatePages EntryWatch
DueWork FlightKey RunKey ObservationRevision Observations ReconciliationStatus
ReplicaConnection ReplicaGrant RangeReceipt ArchivePressure BackupIndeterminate
shared_page live_streams immediate_pages plan_poll subscribe_range watch_entry
next_posture_boundary continuous_posture assignment_withdrawn fire_due
effect_posture schedule_posture due_key wait_key flight_key dead_key project_effects
enroll_reporter require_observation watch_reconciliation reconciliation_status
activate_archive start_archive end_archive confirm_completion discover
retire_reviews anchor_request export_audit audit_publications inspect_audit
run_with_key retire_keyed_runs idempotency_retention_watermark expect_head expected_head
act_expected claim_effect drive_effects due_effects dead_letters resume_probe
tick_schedules set_schedule_posture set_effect_posture next_lease_expiry
acquire_lease renew_lease release_lease archive_step archive_status on_due_work next_due
on_dirty watch_posture watch_postures subscribe_invalidations
""".split())
# Unqualified names like Worker cannot be banned across all crates.
LOCAL = {
    "worth-query-host/src/home/mod.rs": {"Listeners"},
    "worth-net/src/daemon/worker.rs": {"Worker"},
    "worth-net/src/daemon.rs": {"Deadlines", "retry", "Worker"},
    "worth-net/src/server/peer/replica.rs": {"poll", "ping_outstanding"},
    "worth-http/src/live.rs": {"Signal", "State", "Peer"},
    "worth-net/src/projection.rs": {"Slot", "pending"},
    "worth-query-host/src/live/page.rs": {"retry"},
    "worth-query-host/src/live/controller.rs": {"retry"},
    "worth-query-host/src/live/delta.rs": {"retry"},
    "worth-query-host/src/live/grouped.rs": {"retry"},
    "worth-query-host/src/home/replica/read.rs": {"Pending", "Lane", "Route"},
    "worth-query-host/src/home/due.rs": {"Listeners"},
    "worth-query-host/src/home/observed.rs": {"Slot", "Entry", "BranchSlots", "Channel", "Channels"},
    "worth-query-host/src/write/outcome.rs": {"Run", "Committed"},
    "worth-query-host/src/write/act.rs": {"landed"},
    "worth-relational/src/home/publish/cut.rs": {"publish_group"},
    "worth-relational/src/home/reconcile.rs": {"Watchers"},
    "worth-relational/src/home/posture.rs": {"Watchers"},
    "worth-query-host/src/live/pacer.rs": {"Schedule"},
    "worth-query-host/src/memo/store.rs": {"Flight", "Leader"},
    "worth-relational/src/home/keyed.rs": {"Claim"},
    "worth-relational/src/home/live.rs": {"Listener", "Watch"},
}
# A stored time or several flags plus the code deciding when to work.
# A transport offset, a clock sample or a wire enum alone is not a scheduler.
TIMER = re.compile(r"(?:due|deadline|until|retry_at|retry_after|backoff|next_(?:retry|poll|wake|attempt)"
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


def transition_sites(ws):
    """Join state to transitions across files, methods and typed helpers."""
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
            if enums[u.crate].intersection(re.findall(r"\w+", ty)):
                phases.add(name)
            if re.search(r"\b(bool|AtomicBool)\b", ty):
                flags.add(name)
            if TIMER.fullmatch(name) or re.search(r"\b(Instant|Timestamp|Tick)\b", ty):
                times.add(name)
            if re.search(r"\b([iu]64|[iu]32)\b", ty):
                numbers.add(name)
        if times or numbers or phases or len(flags) >= 2:
            shapes[u.crate, t.name].append((flags, times, numbers, phases))
    uses = defaultdict(list)
    for u, f in ws.fns():
        keys = [(u.crate, ty) for ty in f.sig | {f.owner} if (u.crate, ty) in shapes]
        if not keys or f.span[1] >= len(u.src.tokens):
            continue
        start, end = f.span
        tokens = u.src.tokens
        access = [i for i in range(start + 1, end)
                  if tokens[i - 1][1] == "." and tokens[i + 1][1] != "("]
        fields = {tokens[i][1] for i in access}
        reads = {tokens[i][1] for i in access if tokens[i + 1][1] != "="}
        calls = {c.name for c in f.calls}
        clock = bool(f.idents & CLOCK)
        writes = {tokens[i][1] for i in access if tokens[i + 1][1] in ("=", "+=", "-=")}
        # Look for a clock comparison rather than any use of a numeric field.
        order = {"<", ">", "<=", ">="}
        compared = {tokens[i][1] for i in access
                    if tokens[i + 1][1] in order or (i >= start + 3 and tokens[i - 3][1] in order)}
        for key in keys:
            for flags, times, numbers, phases in shapes[key]:
                # A renamed phase matters when it controls work and is
                # advanced by that code. A parsed wire tag alone is lawful.
                if (reads & writes & phases and f.idents & {"if", "match"} and
                        (calls | {f.name}) & {"pump", "poll", "retry", "dispatch", "enqueue", "tick"}):
                    yield u.rel, f.line
                if (clock and any(TIMER.fullmatch(n) for n in compared & times - {"until"}) and
                        calls - {"Some", "Ok", "Err"}):
                    yield u.rel, f.line
                seen = fields & flags
                timed = bool(fields & times or (clock and compared & numbers))
                if clock and compared & writes & (times | numbers):
                    yield u.rel, f.line
                if seen or timed or (f.owner == key[1] and f.name in WORK):
                    uses[key].append((u, f, seen, timed, calls))
    for methods in uses.values():
        pump = any(m.name in {"poll", "retry", "pump", "tick"} for _, m, _, _, _ in methods)
        flags = set().union(*(seen for _, _, seen, _, _ in methods))
        for u, f, seen, timed, calls in methods:
            if u.rel == "crates/worth-signal/src/graph/obligation/record.rs" and f.owner == "Record":
                continue  # canonical obligation transitions
            drives = (calls | {f.name}) & (WORK | WAIT)
            if timed and drives and (calls & (WORK | WAIT) or f.idents & CLOCK or
                                     f.name in {"pump", "tick", "retry"}):
                yield u.rel, f.line
            elif timed and f.idents & CLOCK and pump:
                yield u.rel, f.line
            elif len(flags) >= 2 and seen and (
                    calls & {"poll", "retry", "pump", "schedule", "send", "enqueue"} or
                    f.name in {"poll", "pump", "tick", "retry"}):
                yield u.rel, f.line


def entries(ws):
    machines = set(retained_machines(ws))
    sites = set(transition_sites(ws))
    for u in ws.units:
        local = LOCAL.get(u.rel.removeprefix("crates/"), set())
        watched = FROZEN | local
        if u.crate == "worth-relational":
            watched |= {"InFlight", "Interest", "WatchState"}
        watched |= {name for crate, name in machines if crate == u.crate and
                    (crate, name) != ("worth-signal", "Phase")}
        tokens = u.src.tokens
        # Identical copies must not spend one fingerprint twice.
        # Keep literals in the digest but out of matches.
        lines = defaultdict(list)
        for i, token in enumerate(tokens):
            if u.src.live(i):
                lines[token[2]].append(token)
        covered = set()
        for item in [*u.src.fns, *u.src.types]:
            span = range(item.line, item.end_line + 1)
            block = [t for line in span for t in lines.get(line, ())]
            ids = {v for k, v, _ in block if k == "id"}
            owner = getattr(item, "owner", None)
            names = ids & watched
            # Record placement has an unrelated variant named Keyed.
            if "Keyed" in names and (item.name == "RecordPlacement" or
                    all(i >= 2 and block[i - 2][1] == "RecordPlacement"
                        for i, (_, v, _) in enumerate(block) if v == "Keyed")):
                names.remove("Keyed")
            if owner in watched:
                names.add(owner)
            text = " ".join(v for k, v, _ in block if k not in ("str", "chr"))
            if (getattr(item, "kind", None) in {"struct", "type"} and
                    re.search(r"\b(?:Vec|VecDeque|BTreeMap) < [^;{}>]*\b(?:Fn|FnMut|Sender)\b", text)):
                names.add("callback-registry")
            if re.search(r"\b(?:MemoStore :: acquire|act :: landed)\b", text):
                names.add("frozen-call")
            if re.search(r"\b(?:CommitOutcome :: Committed|Committed :: new|Dispatch \{)", text):
                names.add("release")
            if re.search(r"(?:\.|::) pump\b|\. next_wake \( [^)]", text):
                names.add("frozen-pump")
            if ((u.rel, item.line) in sites or
                    (ids & {"loop", "while", "for"} and ids & WAIT)):
                names.add("work-timer")
            if ({"receipt", "claim", "progress", "generation"} & ids and
                    {"expires_at", "retry_at", "watermark"} & ids and
                    {"insert", "remove", "dispatch", "retire", "write"} & ids):
                names.add("retained-progress")
            covered.update(span)
            if not names:
                continue
            qual = "::".join((*item.module, getattr(item, "qual", item.name)))
            calls = {c.name for c in getattr(item, "calls", ())}
            if owner in watched or item.name in watched or names - watched or names & (calls | local):
                yield mark(u, item.line, qual, names, block)
            else:
                # A shared declaration or caller may shed one dependency
                # without rewriting the exception for every remaining name.
                for token in block:
                    if token[0] == "id" and token[1] in names:
                        yield mark(u, token[2], qual, {token[1]}, [token])
        for line, block in lines.items():
            if line in covered:
                continue
            names = {v for k, v, _ in block if k == "id"} & watched
            for token in block:
                if token[0] == "id" and token[1] in names:
                    yield mark(u, line, "reference", {token[1]}, [token])
        # The durable row registry is a macro invocation, not a Rust enum.
        for i, (_, v, _) in enumerate(tokens[:-2]):
            if v != "system_clusters" or tokens[i + 1][1] != "!" or not u.src.live(i):
                continue
            end = matching(tokens, i + 2)
            start = i + 3
            for j in range(start, end):
                if tokens[j][1] == ";" and j > start:
                    yield mark(u, tokens[start][2], "system_clusters",
                               {"durable-registration"}, tokens[start:j + 1])
                    start = j + 1


def mark(unit, line, qual, names, block):
    key = f"{unit.rel} {qual} {','.join(sorted(names))}"
    if len(block) > 1:
        body = repr([(k, v) for k, v, _ in block]).encode()
        key += " " + sha256(body).hexdigest()[:24]
    return key, unit.where(line)


def audit(guard, ws, baseline):
    allowed = Counter(baseline)
    for key, where in entries(ws):
        if allowed[key]:
            allowed[key] -= 1
        else:
            guard.error(where, "structural ownership: new or changed " + " ".join(key.split()[1:3]))
    for key in sorted(allowed):
        if allowed[key]:
            guard.error(BASE, f"remove stale ownership fingerprint: {key}")


def check(guard, root):
    ws = load(root)
    packages = {p.relative_to(root).as_posix(): p.read_text(encoding="utf-8")
                for p in (root / "packages").glob("*/src/**/*.rs")}
    ws.units.extend(load(root, packages).units)
    baseline = (root / BASE).read_text().splitlines()
    if (root / ".git").exists():
        before = subprocess.run(["git", "show", f"HEAD:{BASE}"], cwd=root,
                                capture_output=True, text=True)
        if before.returncode == 0:
            for added in Counter(baseline) - Counter(before.stdout.splitlines()):
                guard.error(BASE, f"ownership inventory may only shrink: {added}")
    audit(guard, ws, baseline)
