"""Freeze existing lifecycle owners and reject new independent schedulers.

Use the same item extractor as choke_audit. No Rust type resolution or macro
expansion: the source checks supplement the ownership review and rustc seals.
"""
from __future__ import annotations

from collections import Counter, defaultdict
from hashlib import sha256
from pathlib import Path
import io
import re
import subprocess
import tarfile
import sys

from v2_guard_ownership_sites import retained_machines, transition_sites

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
on_dirty watch_posture watch_postures subscribe_invalidations publish_group
effect_pin set_effect_driver observe_watch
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
    "worth-relational/src/time/frontier.rs": {"Occurrence"},
    "worth-relational/src/home/schedules.rs": {"next_wake", "frontier"},
    "worth-relational/src/home/reconcile.rs": {"Watchers"},
    "worth-relational/src/home/posture.rs": {"Watchers"},
    "worth-query-host/src/live/pacer.rs": {"Schedule"},
    "worth-query-host/src/memo/store.rs": {"Flight", "Leader"},
    "worth-relational/src/home/keyed.rs": {"Claim"},
    "worth-relational/src/home/live.rs": {"Listener", "Watch"},
}


def entrances(item):
    """Narrow common method names by the call shapes at their owners."""
    for c in getattr(item, "calls", ()):
        if c.name == "subscribe" and (len(c.args) == 2 or c.receiver == "rel" or "Home" in c.path):
            yield "subscribe"
        if c.name == "landed" and c.kind == "fn" and len(c.args) == 4:
            yield "landed"
        if c.name == "report" and c.args:
            yield "report"
        if c.name == "observed" and c.kind == "method" and len(c.args) == 1:
            yield "observed"
        if c.name == "next_wake" and c.args:
            yield "next_wake"
        if c.name == "acquire" and c.kind == "fn" and len(c.args) == 2:
            yield "acquire"


def entries(ws, bodies=None):
    machines = set(retained_machines(ws))
    sites = set(transition_sites(ws))
    for u in ws.units:
        local = LOCAL.get(u.rel.removeprefix("crates/"), set())
        watched = FROZEN | local
        if u.crate in {"worth-query-host", "worth-net"}:
            watched |= {"take_request"}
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
            names = (ids & watched) | set(entrances(item))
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
            if re.search(r"(?:\.|::) pump\b", text):
                names.add("frozen-pump")
            if (u.rel, item.line) in sites:
                names.add("work-timer")
            if ({"receipt", "claim", "progress", "generation"} & ids and
                    {"expires_at", "retry_at", "watermark"} & ids and
                    {"insert", "remove", "dispatch", "retire", "write"} & ids):
                names.add("retained-progress")
            covered.update(span)
            if not names:
                continue
            qual = "::".join((*item.module, getattr(item, "qual", item.name)))
            key, where = mark(u, item.line, qual, names, block)
            if bodies is not None:
                bodies[key] = block
            yield key, where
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


def excisions(block, dropped):
    """Remove one complete field, arm, statement, call or constructor wrapper.

    Compare the whole remaining token stream. In particular, losing a name
    cannot pay for even a one-token edit to a neighbouring condition.
    """
    values = [v for _, v, _ in block]
    if "release" in dropped:
        dropped = dropped | {"Committed", "Dispatch"}
    for i, (kind, name, _) in enumerate(block):
        if kind != "id" or name not in dropped:
            continue
        if values[i + 1:i + 2] == ["("]:
            end = matching(block, i + 1)
            if values[i - 1] == ".":
                yield values[:i - 1] + values[end + 1:]
                # x.work(...).and_then(|_| x.next()) -> x.next()
                if values[end + 1:end + 7] == [".", "and_then", "(", "|", "_", "|"]:
                    close = matching(block, end + 3)
                    yield values[:i - 2] + values[end + 7:close] + values[close + 1:]
            if values[i - 2:i] == ["CommitOutcome", "::"]:
                yield values[:i - 2] + values[i + 2:end] + values[end + 1:]
        # Only a complete comma/semicolon-delimited member at this depth.
        start = i
        while start and values[start - 1] not in {"{", "}", ",", ";"}:
            start -= 1
        end = start
        while end < len(block) and values[end] not in {",", ";", "}", ")", "]"}:
            if values[end] in {"(", "[", "{"}:
                end = matching(block, end)
            end += 1
        if i < end < len(block) and values[end] in {",", ";"}:
            yield values[:start] + values[end + 1:]


def reductions(before, after, old_bodies, new_bodies):
    """Yield unlicensed entries. Spend exact copies before partial removals."""
    unused = Counter(before) - Counter(after)
    by_item = defaultdict(list)
    for key in unused:
        if key in old_bodies:
            by_item[tuple(key.split()[:2])].append(key)
    for key in (Counter(after) - Counter(before)).elements():
        if key not in new_bodies:
            yield key
            continue
        path, qual, names, _ = key.split()
        kept = set(names.split(","))
        values = [v for _, v, _ in new_bodies[key]]
        for old in by_item[path, qual]:
            prior = set(old.split()[2].split(","))
            # Removing a field can also retire a structural match on
            # an otherwise byte-identical method of that type.
            if unused[old] and kept < prior and (
                    key.split()[3] == old.split()[3] or values in excisions(old_bodies[old], prior - kept)):
                unused[old] -= 1
                break
        else:
            yield key


def git(root, *args):
    return subprocess.check_output(["git", *args], cwd=root)


def previous_source(root, rev):
    archive = git(root, "archive", rev, "--", "crates/*/src/*.rs", "packages/*/src/*.rs")
    with tarfile.open(fileobj=io.BytesIO(archive)) as tree:
        return load(root, {m.name: tree.extractfile(m).read().decode("utf-8")
                           for m in tree if m.isfile()})


def compare(guard, root, rev, inventory, bodies):
    # Missing revisions, unreadable blobs and failed fetches must fail CI.
    if git(root, "ls-tree", rev, "--", BASE):
        before = git(root, "show", f"{rev}:{BASE}").decode().splitlines()
        if not Counter(inventory) - Counter(before):
            return
    else:
        before = None
    old_bodies = {}
    original = [key for key, _ in entries(previous_source(root, rev), old_bodies)]
    if before is None:
        # The first inventory is derived exclusively from the target branch.
        before = original
    for key in reductions(before, inventory, old_bodies, bodies):
        guard.error(BASE, f"ownership inventory may only shrink: {key}")


def audit(guard, ws, baseline, bodies=None):
    allowed = Counter(baseline)
    for key, where in entries(ws, bodies):
        if allowed[key]:
            allowed[key] -= 1
        else:
            guard.error(where, f"structural ownership: new or changed {key}")
    for key in sorted(allowed):
        if allowed[key]:
            guard.error(BASE, f"remove stale ownership fingerprint: {key}")


def check(guard, root, rev=None):
    ws = load(root)
    packages = {p.relative_to(root).as_posix(): p.read_text(encoding="utf-8")
                for p in (root / "packages").glob("*/src/**/*.rs")}
    ws.units.extend(load(root, packages).units)
    baseline = (root / BASE).read_text().splitlines()
    bodies = {}
    audit(guard, ws, baseline, bodies)
    if rev or (root / ".git").exists():
        compare(guard, root, rev or "HEAD", baseline, bodies)
