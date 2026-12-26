"""Count direct dependencies on known lifecycle owners using choke_audit's extractor."""
from collections import Counter
from pathlib import Path
import functools
import io
import subprocess
import sys
import tarfile

sys.path.insert(0, str(Path(__file__).resolve().parent / "choke_audit"))
from workspace import load  # noqa: E402

BASE = "tools/v2_guard_ownership.txt"
# These are references, not file exemptions. Include imports, method values,
# impls, declarations, variant uses and calls (including turbofish).
FROZEN = set("""
EffectState EffectRetry EffectPosture EffectDue EffectDead EffectFlight EffectWait
AdmittedDriver KeyedOutcome KeyedReceiptRow RetentionRow KeyedRun KeyedRuns EffectRecord
SchedulePosture PostureWatch PostureWakes ReconciliationWatch WatchIndex
ReportStatus ObservedValue ReportConnection LeaseState LeaseExpiries
ArchiveState ArchiveStatus FlightState SharedPage WorthNetDaemon
RollbackState CampaignStatus VoterStatus DrainStatus
Subscription Keyed Pacer LiveCursor Watches LiveReport LiveStreamController EntryWatch
DueWork FlightKey RunKey ObservationRevision Observations ReconciliationStatus
ReplicaConnection ReplicaGrant RangeReceipt ArchivePressure BackupIndeterminate
shared_page live_streams plan_poll subscribe_range watch_entry
next_posture_boundary continuous_posture assignment_withdrawn fire_due
effect_posture schedule_posture due_key wait_key flight_key dead_key project_effects
enroll_reporter require_observation watch_reconciliation reconciliation_status
activate_archive start_archive end_archive confirm_completion discover
retire_reviews anchor_request export_audit audit_publications inspect_audit
run_with_key retire_keyed_runs idempotency_retention_watermark expect_head expected_head
act_expected claim_effect drive_effects due_effects dead_letters resume_probe
tick_schedules set_schedule_posture set_effect_posture next_lease_expiry
acquire_lease renew_lease release_lease archive_step archive_status on_due_work next_due
on_dirty watch_posture watch_postures publish_group
effect_pin set_effect_driver observe_watch
""".split())
# Unqualified names like Worker cannot be banned across all crates.
LOCAL = {
    "worth-query-host/src/home/mod.rs": {"Listeners"},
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
    "worth-home/src/schedules.rs": {"next_wake", "frontier"},
    "worth-home/src/reconcile.rs": {"Watchers"},
    "worth-home/src/posture.rs": {"Watchers"},
    "worth-query-host/src/live/pacer.rs": {"Schedule"},
    "worth-query-host/src/memo/store.rs": {"Flight", "Leader"},
    "worth-home/src/keyed.rs": {"Claim"},
    "worth-home/src/live.rs": {"Listener", "Watch"},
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


def entries(ws):
    for u in ws.units:
        yield from unit_entries(u)


@functools.cache  # a unit is one parse of one file, so its entries never change
def unit_entries(u):
    return tuple(each_entry(u))


def each_entry(u):
    # HomeWork binds one operation per graph start for both local and
    # network drivers. Only this owner gets one call of each kind.
    operations = {"drive_effects", "tick_schedules"}
    # Coverage::publications is the public facade for the private verified
    # chain. Allow one delegation here; all other audit callers stay frozen.
    coverage_audit = u.rel == "crates/worth-query-host/src/home/backup.rs"
    watched = FROZEN | LOCAL.get(u.rel.removeprefix("crates/"), set())
    if u.crate in {"worth-query-host", "worth-net"}:
        watched |= {"take_request"}
    if u.crate in {"worth-relational", "worth-home"}:
        watched |= {"InFlight", "Interest", "WatchState"}
    items = {}
    for item in [*u.src.types, *u.src.fns]:
        qual = "::".join((*item.module, getattr(item, "qual", item.name)))
        for line in range(item.line, item.end_line + 1):
            items[line] = qual
        for name in entrances(item):
            if name not in watched:
                yield (u.rel, qual, name), u.where(item.line)

    tokens = u.src.tokens
    for i, (kind, name, line) in enumerate(tokens):
        if kind != "id" or not u.src.live(i):
            continue
        qual = items.get(line, "reference")
        if (u.rel == "crates/worth-query-host/src/home/work.rs"
                and qual == "home::work::HomeWork::advance" and name in operations):
            operations.remove(name)
            continue
        if (coverage_audit and qual == "home::backup::Coverage::publications"
                and name == "audit_publications"):
            coverage_audit = False
            continue
        prev = tokens[i - 1][1] if i else None
        owner = tokens[i - 2][1] if i >= 2 and prev == "::" else None
        if name == "Keyed" and (owner == "RecordPlacement" or qual.endswith("::RecordPlacement")):
            continue
        if (owner, name) in {("CommitOutcome", "Committed"), ("Committed", "new")}:
            name = owner + "::" + name
        elif name == "Dispatch" and i + 1 < len(tokens) and tokens[i + 1][1] == "{":
            name = "Dispatch{}"
        elif name not in watched and not (name == "pump" and prev in {".", "::"}):
            continue
        yield (u.rel, qual, name), u.where(line)


def inventory(text):
    # Repeated names on the same line are separate occurrences.
    counts = Counter()
    for line in text.splitlines():
        path, item, *names = line.split()
        counts.update((path, item, name) for name in names)
    return counts


def git(root, *args):
    return subprocess.check_output(["git", *args], cwd=root)


def home_location(path, item, name, occurrence):
    """Move one pre-split allowance to exactly one owner, never copy it."""
    engine = "crates/worth-relational/src/"
    home = "crates/worth-home/src/"
    # Move ledger codec references from the former method calls to the
    # engine's free functions. No caller retains a moved occurrence.
    record = engine + "effects/record.rs"
    if path == record and item == "effects::record::EffectRecord::decode":
        return record, "effects::record::decode_effect"
    if name == "EffectRecord":
        if (path, item, occurrence) in {
            (engine + "effects/mod.rs", "effects::dispose", 0),
            (engine + "home/effects.rs", "home::effects::record", 1),
        }:
            return record, "effects::record::decode_effect"
        if path == engine + "home/git.rs" and item in {"home::git::cancel_effects", "home::git::Home::redo"}:
            return record, "effects::record::encode_effect"
    # The former public record methods now take a row in the engine.
    # Map the impl receiver and the Home-side mutations exactly once.
    transition = engine + "effects/transition.rs"
    if path == transition:
        if item == "effects::transition::EffectRecord::bump":
            return engine + "effects/record.rs", "effects::record::EffectRecord::bump"
        if item == "reference" and name == "EffectRecord" and occurrence == 1:
            return transition, "effects::transition::schedule_effect"
        return transition, {
            "effects::transition::EffectRecord::reserve": "effects::transition::reserve_effect",
            "effects::transition::EffectRecord::schedule": "effects::transition::schedule_effect",
        }.get(item, item)
    if path == engine + "home/driving.rs":
        if (item, name) == ("home::driving::reserve", "EffectRecord"):
            return transition, "effects::transition::reserve_effect"
        if item == "home::driving::Dispatch::renew" and name in {"EffectState", "InFlight"}:
            return transition, "effects::transition::revise_effect"
        if item == "home::driving::Home::finish_send" and name == "EffectState":
            if occurrence == 1:
                return transition, "effects::transition::revise_effect"
            if occurrence == 2:
                return transition, "effects::transition::schedule_effect"
    if (path == engine + "home/operation.rs" and item == "home::operation::quarantine"
            and name == "EffectRecord" and occurrence == 1):
        return transition, "effects::transition::revise_effect"
    if path == engine + "effects/inbound.rs" and item in {
        "effects::inbound::EffectPin::new", "effects::inbound::check_pin"
    }:
        return home + "ledger.rs", item.replace("effects::inbound::", "ledger::")
    if not path.startswith(engine + "home/"):
        return path, item

    file = path.removeprefix(engine + "home/")
    item = item.removeprefix("home::")
    if file == "mod.rs":
        return home + "lib.rs", item
    if file in {"driving.rs", "group.rs", "receipt.rs"}:
        return home + "publish/" + file, "publish::" + item if item != "reference" else item
    if file == "leases/transition.rs" or (file == "leases.rs" and (
            item == "reference" or item.startswith(("leases::Tx::", "leases::ReadView::")))):
        return engine + file, item
    if (item, name) == ("leases::Home::renew_lease", "LeaseState"):
        return engine + file, "leases::Tx::renew_for"
    if item in {"effects::record", "effects::rewrite", "effects::rewrite_with"}:
        return home + "ledger.rs", item.replace("effects::", "ledger::")
    if item == "live::footprint::WatchFootprint::predicate":
        return home + file, "live::footprint::predicate"
    if item == "reference" and (file, name) in {
        ("due.rs", "dead_key"), ("due.rs", "due_key"), ("due.rs", "flight_key"),
        ("operation.rs", "wait_key"),
    }:
        return engine + "lib.rs", item
    if (item, name) == ("backup::rows::system_cell", "KeyedReceiptRow"):
        return engine + "keyed.rs", "keyed::validate_keyed_row"
    if file == "keyed.rs" and item != "keyed::run_key" and name in {
        "KeyedReceiptRow", "RetentionRow", "KeyedRuns"
    }:
        return engine + file, {
            "keyed::Home::run_keyed": ("keyed::Tx::decide_key" if occurrence < 2
                                       else "keyed::Tx::record_keyed_receipt"),
            "keyed::Home::retire_keyed_runs": "keyed::DbRoot::retire_receipts",
            "keyed::watermark_of": "keyed::retention_watermark",
        }.get(item, item)
    return home + file, item


def relocate_home(counts):
    if any(path.startswith("crates/worth-home/src/") for path, _, _ in counts):
        return counts
    if not any(path.startswith("crates/worth-relational/src/home/") for path, _, _ in counts):
        return counts
    return Counter((*home_location(*key, i), key[2])
                   for key, count in counts.items() for i in range(count))


# The audience-wide page watch and its signal gave way to one interest per
# relayed page and per watched record on the same audience subscription.
# Each row moves one retired allowance to the one reference that replaced it.
_LIVE, _HOST, _NET = ("crates/worth-home/src/live", "crates/worth-query-host/src/live/",
                      "crates/worth-net/src/projection.rs")
_PAGES, _STREAMS = "live::controller::ImmediatePages", "live::controller::LiveStreamController"
_RELAYED, _RECORD = "live::relayed::", "live::record::"
_WHOLE = "live::Home::subscribe_invalidations"
PAGE_INTERESTS = [
    ((_NET, "reference", "ImmediatePages"), (_NET, "reference", "LiveStreamController")),
    ((_NET, "projection::Open", "ImmediatePages"),
     (_NET, "projection::Open", "LiveStreamController")),
    ((_NET, "projection::Routes", "ImmediatePages"),
     (_NET, "projection::Routes", "LiveStreamController")),
    ((_NET, "projection::Routes::join", "next_posture_boundary"),
     (_NET, "projection::Routes::register", "next_posture_boundary")),
    ((_HOST + "controller.rs", _STREAMS + "::cursor", "subscribe"),
     (_HOST + "controller.rs", _STREAMS + "::interest", "subscribe")),
    ((_HOST + "controller.rs", _STREAMS + "::immediate_pages", "immediate_pages"),
     (_HOST + "controller.rs", _STREAMS + "::interest", "Subscription")),
    ((_HOST + "controller.rs", _STREAMS + "::immediate_pages", "subscribe_invalidations"),
     (_HOST + "controller.rs", _STREAMS + "::interest", "continuous_posture")),
    ((_HOST + "controller.rs", "reference", "ImmediatePages"),
     (_HOST + "relayed.rs", "reference", "Subscription")),
    ((_HOST + "controller.rs", "reference", "LiveStreamController"),
     (_HOST + "relayed.rs", "reference", "LiveStreamController")),
    ((_HOST + "controller.rs", _PAGES, "Subscription"),
     (_HOST + "relayed.rs", _RELAYED + "RelayedPage", "Subscription")),
    ((_HOST + "controller.rs", _PAGES, "ImmediatePages"),
     (_HOST + "relayed.rs", _RELAYED + "Audience", "LiveStreamController")),
    *[((_HOST + "controller.rs", _PAGES + "::next_posture_boundary", "next_posture_boundary"),
       (_HOST + "relayed.rs", _RELAYED + "RelayedPage::next_posture_boundary",
        "next_posture_boundary"))] * 2,
    ((_HOST + "controller.rs", _STREAMS + "::immediate_pages", "ImmediatePages"),
     (_HOST + "relayed.rs", _RELAYED + "RelayedPage::open", "LiveStreamController")),
    ((_HOST + "controller.rs", _STREAMS + "::immediate_pages", "ImmediatePages"),
     (_HOST + "relayed.rs", _RELAYED + "RelayedPage::open", "on_dirty")),
    ((_LIVE + ".rs", _WHOLE, "Subscription"), (_HOST + "record.rs", "reference", "Subscription")),
    ((_LIVE + ".rs", _WHOLE, "Listener"),
     (_HOST + "record.rs", _RECORD + "RecordWatch", "Subscription")),
    ((_LIVE + ".rs", _WHOLE, "subscribe_invalidations"),
     (_HOST + "record.rs", _RECORD + "Home::watch_record", "subscribe")),
    ((_LIVE + ".rs", _WHOLE, "DirtySignal"),
     (_HOST + "record.rs", _RECORD + "Home::watch_record", "on_dirty")),
]


def relocate_page_interests(counts):
    for retired, owner in PAGE_INTERESTS:
        if counts[retired]:
            counts[retired] -= 1
            counts[owner] += 1
    return counts


def relocate(counts):
    return relocate_page_interests(relocate_home(counts))


def previous_counts(root, rev):
    if git(root, "ls-tree", rev, "--", BASE):
        return relocate(inventory(git(root, "show", f"{rev}:{BASE}").decode()))
    # First landing: count only what was already in the target branch.
    archive = git(root, "archive", rev, "--", "crates/*/src/*.rs", "packages/*/src/*.rs")
    with tarfile.open(fileobj=io.BytesIO(archive)) as tree:
        ws = load(root, {m.name: tree.extractfile(m).read().decode("utf-8")
                         for m in tree if m.isfile()})
    return relocate(Counter(key for key, _ in entries(ws)))


def check(guard, root, rev=None):
    allowed = inventory((root / BASE).read_text(encoding="utf-8"))
    if rev or (root / ".git").exists():
        for key in allowed - previous_counts(root, rev or "HEAD"):
            guard.error(BASE, "ownership inventory may only shrink: " + " ".join(key))

    ws = load(root, read=guard.tree.read)
    packages = {p.relative_to(root).as_posix(): p.read_text(encoding="utf-8")
                for p in (root / "packages").glob("*/src/**/*.rs")}
    ws.units.extend(load(root, packages).units)
    for key, where in entries(ws):
        if allowed[key]:
            allowed[key] -= 1
        else:
            guard.error(where, "structural ownership: new dependency " + " ".join(key))
    for key, count in allowed.items():
        if count:
            guard.error(BASE, f"remove stale ownership entry ({count}): " + " ".join(key))
