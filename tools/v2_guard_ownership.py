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
DueWork FlightKey IdempotencyKey ObservationRevision Observations ReconciliationStatus
ReplicaConnection ReplicaGrant RangeReceipt ArchivePressure BackupIndeterminate
shared_page live_streams plan_poll subscribe_range watch_entry
next_posture_boundary continuous_posture assignment_withdrawn fire_due
effect_posture schedule_posture due_key wait_key flight_key dead_key project_effects
enroll_reporter require_observation watch_reconciliation reconciliation_status
activate_archive start_archive end_archive confirm_completion discover
retire_reviews anchor_request export_audit audit_publications inspect_audit
run_with_key retire_keyed_runs idempotency_retention_watermark expect_head expected_head
act_reviewed claim_effect drive_effects due_effects dead_letters resume_probe
tick_schedules set_schedule_posture set_effect_posture next_lease_expiry
acquire_lease renew_lease release_lease archive_step archive_status on_due_work next_due
on_dirty watch_posture watch_postures publish_group
effect_pin set_effect_driver observe_watch
""".split())
# Unqualified names like Worker cannot be banned across all crates.
LOCAL = {
    "worth-query-runtime/src/core/mod.rs": {"Listeners"},
    "worth-net/src/daemon.rs": {"Deadlines", "retry", "Worker"},
    "worth-net/src/server/peer/replica.rs": {"poll", "ping_outstanding"},
    "worth-http/src/live.rs": {"Signal", "State", "Peer"},
    "worth-net/src/projection.rs": {"Slot", "pending"},
    "worth-query-host/src/live/page.rs": {"retry"},
    "worth-query-host/src/live/controller.rs": {"retry"},
    "worth-query-host/src/live/delta.rs": {"retry"},
    "worth-query-host/src/live/grouped.rs": {"retry"},
    "worth-query-runtime/src/core/replica/read.rs": {"Pending", "Lane", "Route"},
    "worth-query-runtime/src/core/due.rs": {"Listeners"},
    "worth-query-runtime/src/core/observed.rs": {"Slot", "Entry", "BranchSlots", "Channel", "Channels"},
    "worth-query-host/src/write/act.rs": {"landed"},
    "worth-home/src/schedules.rs": {"next_wake", "frontier"},
    "worth-home/src/reconcile.rs": {"Watchers"},
    "worth-home/src/posture.rs": {"Watchers"},
    "worth-query-host/src/live/pacer.rs": {"Schedule"},
    "worth-query-runtime/src/memo/store.rs": {"Flight", "Leader"},
    "worth-home/src/keyed.rs": {"Claim"},
    "worth-home/src/live.rs": {"Listener", "Watch"},
}


def entrances(item, application):
    """Narrow common method names by the call shapes at their owners."""
    for c in getattr(item, "calls", ()):
        if c.name == "subscribe" and (len(c.args) == 2 or c.receiver == "rel" or "Home" in c.path):
            yield "subscribe"
        if c.name == "landed" and c.kind == "fn" and len(c.args) == 4:
            yield "landed"
        if c.name == "report" and c.args:
            # Session::report(sequence, value) is a public facade. Keep
            # the internal call shapes and all frozen identifiers covered.
            if application and (
                (c.kind == "method" and len(c.args) == 2)
                or (c.path[-2:] == ("Session", "report") and len(c.args) == 3)
            ):
                continue
            yield "report"
        if c.name == "observed" and c.kind == "method" and len(c.args) == 1:
            yield "observed"
        if c.name == "next_wake" and c.args:
            yield "next_wake"
        if c.name == "acquire" and c.kind == "fn" and (len(c.args) == 2 or "MemoStore" in c.path):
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
    coverage_audit = u.rel == "crates/worth-query-runtime/src/core/backup.rs"
    # error_backup_indeterminate is the single opaque-Error accessor for
    # OpsErrorExt::backup_indeterminate. All other callers stay frozen.
    backup_indeterminate_facade = u.rel == "crates/worth-query-runtime/src/error/detail.rs"
    watched = FROZEN | LOCAL.get(u.rel.removeprefix("crates/"), set())
    # The public action API delegates idempotency to the host. Keep the
    # host's own references and the subscription variant inventoried.
    consumer = (
        u.rel.startswith("packages/") and u.rel.split("/")[2:3] == ["src"]
    )
    if consumer:
        watched -= {"act_reviewed", "IdempotencyKey"}
    if u.crate in {"worth-query-runtime", "worth-query-host", "worth-query-open", "worth-query-ops", "worth-query-settle", "worth-net"}:
        watched |= {"take_request"}
    if u.crate in {"worth-relational", "worth-home"}:
        watched |= {"InFlight", "Interest", "WatchState"}
    items = {}
    for item in [*u.src.types, *u.src.fns]:
        qual = "::".join((*item.module, getattr(item, "qual", item.name)))
        for line in range(item.line, item.end_line + 1):
            items[line] = qual
        for name in entrances(item, u.rel.startswith("packages/")):
            if name not in watched:
                yield (u.rel, qual, name), u.where(item.line)

    tokens = u.src.tokens
    for i, (kind, name, line) in enumerate(tokens):
        if kind != "id" or not u.src.live(i):
            continue
        qual = items.get(line, "reference")
        if (u.rel == "crates/worth-query-ops/src/work.rs"
                and qual == "work::HomeWork::advance" and name in operations):
            operations.remove(name)
            continue
        if (coverage_audit and qual == "core::backup::Coverage::publications"
                and name == "audit_publications"):
            coverage_audit = False
            continue
        if (backup_indeterminate_facade
                and qual == "error::detail::error_backup_indeterminate"
                and name == "BackupIndeterminate"):
            backup_indeterminate_facade = False
            continue
        if u.rel == "crates/worth-query-runtime/src/lib.rs" and qual == "reference":
            continue
        prev = tokens[i - 1][1] if i else None
        owner = tokens[i - 2][1] if i >= 2 and prev == "::" else None
        if consumer and name == "Keyed" and owner in {None, "Run"}:
            continue
        # These wire variants are unrelated to the Keyed subscription.
        if name == "Keyed" and (
            owner in {"RecordPlacement", "EmittedEndpoint"} or qual.endswith("::RecordPlacement")
            or qual.endswith("::EmittedEndpoint")
            or (owner == "Self" and "::EmittedEndpoint::" in qual)
        ):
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


# The audience-wide page watch and its signal gave way to one interest per
# relayed page on the same audience subscription.
# Each row moves one retired allowance to the one reference that replaced it.
_HOST, _NET = "crates/worth-query-host/src/live/", "crates/worth-net/src/projection.rs"
_PAGES, _STREAMS = "live::controller::ImmediatePages", "live::controller::LiveStreamController"
_RELAYED = "live::relayed::"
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
]


def relocate_page_interests(counts):
    # The record and page paths now share callback registration. Move the
    # retired cursor declaration to the display facade and the one boundary
    # lookup to the cursor's minimum of posture and accepted deadline.
    cursor = _HOST + "cursor.rs"
    for old, new in [
        ((cursor, "live::cursor::LiveCursor::on_dirty", "on_dirty"),
         (_HOST + "display.rs", "live::display::LiveDisplay::on_dirty", "on_dirty")),
        ((cursor, "live::cursor::LiveCursor::next_posture_boundary", "next_posture_boundary"),
         (cursor, "live::cursor::LiveCursor::earliest_wake", "next_posture_boundary")),
    ]:
        if counts[old]:
            counts[old] -= 1
            counts[new] += 1
    # An inventory without the retired signal has already moved.
    if not counts[_HOST + "controller.rs", _STREAMS + "::immediate_pages", "immediate_pages"]:
        return counts
    for retired, owner in PAGE_INTERESTS:
        if counts[retired]:
            counts[retired] -= 1
            counts[owner] += 1
    return counts


def relocate_host_handles(counts):
    # Normalize the old paths and method owners one for one. A dependency
    # left on a retired handle or duplicated on Home still fails the check.
    moved = Counter()
    for (file, owner, name), count in counts.items():
        if file.startswith("crates/worth-query-host/src/"):
            file = file.replace("/read/memo/", "/memo/answers/")
            owner = (owner.replace("read::memo::", "memo::answers::")
                     .replace("home::storage::HomeStorage::", "home::storage::Home::")
                     .replace("effects::HomeEffectLedger::next_due", "effects::Home::next_effect_due")
                     .replace("effects::HomeEffectLedger::report", "effects::Home::report_effect")
                     .replace("effects::HomeEffectLedger::", "effects::Home::"))
        moved[file, owner, name] += count
    counts = moved

    # Move only the original references from typed handles to their inner
    # owners. A second copy on either side still fails the ownership check.
    for path, before, after, names in [
        ("live/changes.rs", "live::changes::Session::changes",
         "live::changes::SessionCore::changes", "LiveCursor"),
        ("memo/answers/mod.rs", "memo::answers::PinnedSnapshot::produce_memo",
         "memo::answers::PinnedCore::resolve", "FlightKey acquire"),
        ("schedule.rs", "schedule::Home::tick_schedules",
         "schedule::ScheduleRegistry::tick", "fire_due"),
        ("session/mod.rs", "session::Session",
         "session::SessionCore", "Watches"),
        ("write/observed.rs", "write::observed::Draft::require_fresh",
         "write::observed::DraftCore::require_fresh", "ObservedValue ObservedValue ObservedValue"),
    ]:
        file = "crates/worth-query-host/src/" + path
        for name in names.split():
            key = file, before, name
            if counts[key]:
                counts[key] -= 1
                counts[file, after, name] += 1
    # The same election moved from the pin into the installed-question
    # engine. Transfer at most the original import and acquisition.
    memo = "crates/worth-query-host/src/memo/answers/"
    for before, after, name in [
        ("reference", "reference", "FlightKey"),
        ("memo::answers::PinnedCore::resolve", "memo::answers::engine::recall::Engine::begin", "FlightKey"),
        ("memo::answers::PinnedCore::resolve", "memo::answers::engine::recall::Engine::begin", "acquire"),
    ]:
        old = memo + "mod.rs", before, name
        if counts[old]:
            counts[old] -= 1
            counts[memo + "engine/recall.rs", after, name] += 1
    return counts


def relocate_reviewed_writes(counts, root, rev):
    # The session still owns the two conditional write signatures. Their
    # draft fence is now carried by the mandatory key into keyed admission.
    host = "crates/worth-query-host/src/"
    session = host + "session/mod.rs"
    owner = "session::Session::"
    action = "act_reviewed"
    before = action.replace("reviewed", "expected")
    if not counts[session, owner + before, before]:
        return counts
    draft = (host + "write/preconditions.rs", "write::preconditions::Draft::expect_head", "expect_head")
    for old, new in [
        ((session, owner + before, before), (session, owner + action, action)),
        ((session, owner + "try_" + before, "expect_head"),
         (session, owner + "try_" + action, "RunKey")),
        (draft, (session, owner + action, "RunKey")),
        (draft, (host + "write/keyed.rs", "write::keyed::RunKey::reviewed", "Keyed")),
    ]:
        if counts[old]:
            counts[old] -= 1
            counts[new] += 1
    # Both quarantine writers previously called the fallible session door
    # directly. That spelling wasn't in FROZEN. Verify the actual base callers
    # before accounting for the single key they now share in Reviewed::stage.
    jobs = "crates/worth-jobs/src/"
    old_call = (".try_" + before + "::<").encode()
    if all(git(root, "show", f"{rev}:{jobs}{kind}_quarantine.rs").count(old_call) == 1
           for kind in ("job", "inbox")):
        counts[jobs + "basis.rs", "basis::Reviewed::stage", "RunKey"] += 1
    return counts


def relocate_action_requests(counts):
    # The typed builder accepts the key once. HTTP no longer constructs
    # the keyed variant. Fresh and reviewed requests share one binding.
    write = "crates/worth-query-host/src/write/"
    outcome = write + "outcome.rs"
    keyed = write + "keyed.rs"
    run = write + "run.rs"
    # The HTTP key import and constructor moved together into the shared
    # key function for ordinary, reviewed and approved requests.
    http_key = ("crates/worth-http/src/router/actions.rs", "router::actions::Action::key", "RunKey")
    for old, new in [
        # A review no longer owns a second key alongside Repeat. Its
        # execution-only head fence now lives at the draft application.
        ((run, "write::run::Run", "RunKey"),
         (run, "write::run::Request::apply", "expect_head")),
        (("crates/worth-http/src/router.rs", "reference", "RunKey"), http_key),
        (("crates/worth-http/src/router.rs", "router::Action::run", "RunKey"), http_key),
        ((outcome, "write::outcome::Run", "Run"),
         (run, "write::run::Run::with_request_key", "RunKey")),
        ((outcome, "write::outcome::Run", "RunKey"),
         (outcome, "write::outcome::Repeat", "RunKey")),
        ((outcome, "write::outcome::Run", "Keyed"),
         (outcome, "write::outcome::Repeat", "Keyed")),
        ((keyed, "write::keyed::RunKey::reviewed", "Keyed"),
         (keyed, "write::keyed::RunKey::bind", "Keyed")),
        (("crates/worth-http/src/router.rs", "router::Action::run", "Keyed"),
         (run, "write::run::Run::resolve", "Keyed")),
    ]:
        if counts[old]:
            counts[old] -= 1
            counts[new] += 1
    return counts


def relocate_query_role_split(counts):
    # One-for-one relocation of existing query-host ownership entries across
    # the internal `worth-query-runtime` core and the `open`/`ops` facades.
    host = "crates/worth-query-host/src/"
    runtime = "crates/worth-query-runtime/src/"
    ops = "crates/worth-query-ops/src/"
    runtime_files = {
        "config/mod.rs": ("config/mod.rs", lambda o: o),
        "error/convert.rs": ("error/convert.rs", lambda o: o),
        "home/backup.rs": ("core/backup.rs", lambda o: o.replace("home::", "core::")),
        "home/mod.rs": ("core/mod.rs", lambda o: o.replace("home::", "core::")),
        "home/observed.rs": ("core/observed.rs", lambda o: o.replace("home::", "core::")),
        "home/observed/connection.rs": (
            "core/observed/connection.rs",
            lambda o: o.replace("home::", "core::").replace("::enroll_reporter", "::open_reporter"),
        ),
        "home/replica/mod.rs": ("core/replica/mod.rs", lambda o: o.replace("home::", "core::")),
        "home/replica/read.rs": ("core/replica/read.rs", lambda o: o.replace("home::", "core::")),
        "kernel/mod.rs": ("kernel/mod.rs", lambda o: o),
        "kernel/pacer_kernel.rs": ("kernel/pacer_kernel.rs", lambda o: o),
        "memo/mod.rs": ("memo/mod.rs", lambda o: o),
        "memo/store.rs": ("memo/store.rs", lambda o: o),
    }
    ops_files = {
        "effects.rs": (
            "ops_home/effects.rs",
            lambda o: o.replace("effects::Home::", "ops_home::effects::OpsHome::"),
        ),
        "home/governance.rs": (
            "governance.rs",
            lambda o: o.replace("home::governance::", "governance::"),
        ),
        "home/storage.rs": (
            "ops_home/storage.rs",
            lambda o: o.replace("home::storage::Home::", "ops_home::storage::OpsHome::"),
        ),
        "reconcile.rs": (
            "ops_home/reconcile.rs",
            lambda o: o.replace("reconcile::Home::", "ops_home::reconcile::OpsHome::"),
        ),
    }
    ops_lib_names = {
        "ArchiveState", "ArchiveStatus", "EffectPosture", "EffectState",
        "LeaseState", "RangeReceipt", "ReconciliationStatus", "ReplicaConnection",
        "ReportConnection", "SchedulePosture", "audit_publications", "inspect_audit",
    }
    moved = Counter()
    for (file, owner, name), count in counts.items():
        if not file.startswith(host):
            moved[file, owner, name] += count
            continue
        rel = file.removeprefix(host)
        if rel in runtime_files:
            nf, fn = runtime_files[rel]
            if rel == "home/mod.rs" and owner == "reference" and name in {"ReportStatus", "ReportConnection"}:
                moved[ops + "lib.rs", "reference", name] += count
            else:
                moved[runtime + nf, fn(owner), name] += count
        elif rel in ops_files:
            nf, fn = ops_files[rel]
            if rel == "effects.rs" and owner == "reference" and name == "EffectRecord":
                moved[ops + "lib.rs", "reference", name] += count
            else:
                moved[ops + nf, fn(owner), name] += count
        elif rel == "write/leases.rs" and owner.startswith("write::leases::Home::"):
            moved[ops + "ops_home/mod.rs", owner.replace("write::leases::Home::", "ops_home::OpsHome::"), name] += count
        elif rel == "schedule.rs":
            if owner == "schedule::ScheduleRegistry::tick" and name == "fire_due":
                moved[runtime + "core/schedules.rs", "core::schedules::run_schedules", name] += count
            else:
                moved[ops + "ops_home/schedule.rs", owner.replace("schedule::Home::", "ops_home::schedule::OpsHome::"), name] += count
        elif rel == "lib.rs" and owner == "reference" and name == "EffectRetry":
            moved["crates/worth-query-open/src/lib.rs", "reference", name] += count
        elif rel == "lib.rs" and owner == "reference" and name in ops_lib_names:
            moved[ops + "lib.rs", "reference", name] += count
        elif rel == "session/branches.rs" and owner == "reference" and name == "EffectPosture":
            moved[ops + "ext/read_ops.rs", "ext::read_ops::OpsSessionExt::branch_effect_posture", name] += count
        elif rel == "session/branches.rs" and owner == "session::branches::SessionBranches::effect_posture":
            moved[ops + "ext/read_ops.rs", "ext::read_ops::Session::branch_effect_posture", name] += count
        elif rel == "session/observed.rs" and owner == "reference" and name == "ReportConnection":
            moved[ops + "ext/read_ops.rs", "ext::read_ops::OpsSessionExt::enroll_reporter", name] += count
        elif rel == "session/observed.rs" and owner == "session::observed::Session::enroll_reporter":
            if name == "ReportConnection":
                moved[ops + "ext/read_ops.rs", "ext::read_ops::Session::enroll_reporter", name] += count
            else:
                moved[ops + "ext/read_ops.rs", "ext::read_ops::OpsSessionExt::enroll_reporter", name] += 1
                moved[ops + "ext/read_ops.rs", "ext::read_ops::Session::enroll_reporter", name] += count - 1
        else:
            moved[file, owner, name] += count
    return moved


def relocate_host_surface_collapse(counts):
    # One-for-one relocation of existing host/ops/http ownership entries during
    # Phase 6 host userland surface collapse. Every move accounts for at most
    # the original entry; retired entries (`Session::act_reviewed` -> `Run::reviewed`,
    # host `ReportStatus`) are dropped so the total inventory strictly shrinks.
    host = "crates/worth-query-host/src/"
    ops = "crates/worth-query-ops/src/"
    http = "crates/worth-http/src/"
    moves = [
        # Plan still owns one explicit retry key. Only execution knows the
        # principal under which to derive the declared key.
        ((host + "write/plan.rs", "write::plan::Plan", "IdempotencyKey"),
         (host + "write/plan.rs", "write::plan::Retry", "IdempotencyKey")),
        ((host + "write/plan.rs", "write::plan::Plan::installed", "IdempotencyKey"),
         (host + "write/plan.rs", "write::plan::Plan::resolve", "IdempotencyKey")),
        # Native declarations move the same admission and receipt owners.
        ((host + "write/run.rs", "write::run::Request::apply", "expect_head"),
         (host + "write/plan.rs", "write::plan::Request::apply", "expect_head")),
        (("crates/worth-query-host/src/write/keyed.rs", "write::keyed::RunKey::issued", "KeyedRun"),
         ("crates/worth-query-host/src/write/keyed.rs", "write::keyed::IdempotencyKey::issued", "KeyedRun")),
        (("crates/worth-query-host/src/write/run.rs", "write::run::Run::resolve", "Keyed"),
         ("crates/worth-query-host/src/write/plan.rs", "write::plan::Plan::resolve", "Keyed")),
        (("crates/worth-relational/src/commit/splice.rs", "commit::splice::apply_home", "KeyedReceiptRow"),
         ("crates/worth-relational/src/commit/stage.rs", "commit::stage::prepare", "KeyedReceiptRow")),
        (("crates/worth-relational/src/rows/codec/keyed.rs", "rows::codec::keyed::KeyedReceiptRow::recording", "KeyedRuns"),
         ("crates/worth-relational/src/rows/codec/keyed.rs", "rows::codec::keyed::KeyedReceiptRow::bind_merge", "KeyedRuns")),
        ((http + "source.rs", "source::LiveSource::new", "on_dirty"),
         (http + "source.rs", "source::LiveSource::attach", "on_dirty")),
        ((http + "source.rs", "source::LiveSource::new", "next_posture_boundary"),
         (http + "source.rs", "source::LiveSource::attach", "next_posture_boundary")),
        ((host + "live/cursor.rs", "live::cursor::LiveDelivery::posture", "continuous_posture"),
         (host + "live/cursor.rs", "live::cursor::LiveDelivery::posture_inner", "continuous_posture")),
        ((host + "live/changes.rs", "live::changes::Changes::on_dirty", "on_dirty"),
         (ops + "live.rs", "live::Changes::on_dirty", "on_dirty")),
        ((host + "live/changes.rs", "live::changes::Changes::next_posture_boundary", "next_posture_boundary"),
         (ops + "live.rs", "live::Changes::next_posture_boundary", "next_posture_boundary")),
        ((host + "session/mod.rs", "session::Session::act_reviewed", "RunKey"),
         (host + "write/run.rs", "write::run::Run", "RunKey")),
        ((host + "session/mod.rs", "session::Session::try_act_reviewed", "RunKey"),
         (host + "write/run.rs", "write::run::Run::reviewed", "RunKey")),
        # The read head carries the same lease dependency after the surface cutover.
        ((ops + "ext/read_ops.rs", "ext::read_ops::PinnedSnapshotOpsExt::lease", "LeaseState"),
         (ops + "ext/read_ops.rs", "ext::read_ops::ReadHeadOpsExt::lease", "LeaseState")),
        ((ops + "ext/read_ops.rs", "ext::read_ops::PinnedSnapshot::lease", "LeaseState"),
         (ops + "ext/read_ops.rs", "ext::read_ops::ReadHead::lease", "LeaseState")),
        ((host + "read/access.rs", "reference", "LeaseState"),
         (ops + "ext/read_ops.rs", "ext::read_ops::ReadHeadOpsExt::lease", "LeaseState")),
        ((host + "read/access.rs", "read::access::PinnedSnapshot::lease", "LeaseState"),
         (ops + "ext/read_ops.rs", "ext::read_ops::ReadHead::lease", "LeaseState")),
        ((host + "lib.rs", "reference", "ObservedValue"),
         (ops + "lib.rs", "reference", "ObservedValue")),
        ((host + "session/observed.rs", "reference", "ObservedValue"),
         (ops + "ext/session_ops.rs", "ext::session_ops::OpsSessionExt::observed", "ObservedValue")),
        ((host + "session/observed.rs", "session::observed::Session::observed", "ObservedValue"),
         (ops + "ext/session_ops_impl.rs", "ext::session_ops_impl::Session::observed", "ObservedValue")),
        ((host + "session/observed.rs", "reference", "ReportStatus"),
         (ops + "ext/session_ops.rs", "ext::session_ops::OpsSessionExt::report", "ReportStatus")),
        ((host + "session/observed.rs", "session::observed::Session::report", "ReportStatus"),
         (ops + "ext/session_ops_impl.rs", "ext::session_ops_impl::Session::report", "ReportStatus")),
        ((host + "session/observed.rs", "session::observed::Session::report", "report"),
         (ops + "ext/session_ops_impl.rs", "ext::session_ops_impl::Session::report", "report")),
        ((ops + "ext/read_ops.rs", "ext::read_ops::OpsSessionExt::branch_effect_posture", "EffectPosture"),
         (ops + "ext/session_ops.rs", "ext::session_ops::OpsSessionExt::branch_effect_posture", "EffectPosture")),
        ((ops + "ext/read_ops.rs", "ext::read_ops::OpsSessionExt::enroll_reporter", "ReportConnection"),
         (ops + "ext/session_ops.rs", "ext::session_ops::OpsSessionExt::enroll_reporter", "ReportConnection")),
        ((ops + "ext/read_ops.rs", "ext::read_ops::OpsSessionExt::enroll_reporter", "enroll_reporter"),
         (ops + "ext/session_ops.rs", "ext::session_ops::OpsSessionExt::enroll_reporter", "enroll_reporter")),
        ((ops + "ext/read_ops.rs", "ext::read_ops::Session::branch_effect_posture", "EffectPosture"),
         (ops + "ext/session_ops_impl.rs", "ext::session_ops_impl::Session::branch_effect_posture", "EffectPosture")),
        ((ops + "ext/read_ops.rs", "ext::read_ops::Session::branch_effect_posture", "EffectPosture"),
         (ops + "ext/session_ops_impl.rs", "ext::session_ops_impl::Session::branch_effect_posture", "EffectPosture")),
        ((ops + "ext/read_ops.rs", "ext::read_ops::Session::branch_effect_posture", "effect_posture"),
         (ops + "ext/session_ops_impl.rs", "ext::session_ops_impl::Session::branch_effect_posture", "effect_posture")),
        ((ops + "ext/read_ops.rs", "ext::read_ops::Session::enroll_reporter", "ReportConnection"),
         (ops + "ext/session_ops_impl.rs", "ext::session_ops_impl::Session::enroll_reporter", "ReportConnection")),
        ((ops + "ext/read_ops.rs", "ext::read_ops::Session::enroll_reporter", "enroll_reporter"),
         (ops + "ext/session_ops_impl.rs", "ext::session_ops_impl::Session::enroll_reporter", "enroll_reporter")),
        (("crates/worth-home/src/effects.rs", "effects::Home::report", "EffectRetry"),
         ("crates/worth-home/src/effects.rs", "effects::Home::publish_effect_outcome", "EffectRetry")),
    ]
    for old, new in moves:
        if counts[old]:
            counts[old] -= 1
            counts[new] += 1
    return counts


def relocate_plan_keys(counts, root, rev):
    """Follow the existing keyed entry points across the Plan cutover."""
    host = "crates/worth-query-host/src/"
    write = host + "write/"
    plan = write + "plan.rs"
    keyed = write + "keyed.rs"
    run = write + "run.rs"
    moves = {
        (run, "write::run::Run::reviewed"): (host + "session/approval.rs", "session::approval::Session::plan_reviewed"),
        (run, "write::run::Run::with_request_key"): (plan, "write::plan::Plan::keyed"),
        (keyed, "write::keyed::RunKey"): (keyed, "write::keyed::IdempotencyKey"),
    }
    if not counts[keyed, "write::keyed::RunKey", "RunKey"]:
        return counts
    for (path, item, name), count in list(counts.items()):
        if name == "RunKey" and count:
            counts[path, item, name] -= count
            new_path, new_item = moves.get((path, item), (path, item))
            counts[new_path, new_item, "IdempotencyKey"] += count
    # The host installs the key instead of asking the key to bind itself.
    bind = (keyed, "write::keyed::RunKey::bind", "Keyed")
    if counts[bind]:
        counts[bind] -= 1
        counts[plan, "write::plan::Plan::installed", "IdempotencyKey"] += 1
    # These previously carried the key inside Repeat or Run. Check the
    # original declaration before counting the now-explicit key argument.
    for before, token, after, item in [
        (run, b"    repeat: Repeat,", plan, "write::plan::Plan"),
        (host + "session/mod.rs", b"run: Run<'_, A>", host + "session/mod.rs", "session::Session::act_keyed"),
        ("crates/worth-query-ops/src/lib.rs", b"IdempotencyKey,", "crates/worth-query-ops/src/lib.rs", "reference"),
    ]:
        if token in git(root, "show", f"{rev}:{before}"):
            counts[after, item, "IdempotencyKey"] += 1
    return counts


def relocate_live_and_plan(counts):
    """Move only the existing owner's tokens across the live and plan renames."""
    host = "crates/worth-query-host/src/"
    page = host + "live/page.rs"
    approval = host + "session/approval.rs"
    owners = {
        (host + "live/display.rs", "live::display::LiveDisplay::on_dirty"):
            (host + "live/watch.rs", "live::watch::Watch::on_dirty"),
        (approval, "session::approval::Session::plan_reviewed"): (approval, "reference"),
    }
    for method in ("drive", "open", "on_dirty", "next_posture_boundary"):
        owners[page, f"live::page::Live::{method}"] = page, f"live::page::LivePage::{method}"
    for method in ("on_dirty", "next_posture_boundary"):
        owners["crates/worth-query-ops/src/live.rs", f"live::Changes::{method}"] = (
            host + "live/changes.rs", f"live::changes::Changes::{method}")
    for (path, item, token), count in list(counts.items()):
        if count and (path, item) in owners:
            counts[path, item, token] -= count
            counts[(*owners[path, item], token)] += count
    # The application prelude replaces the unused operator re-export.
    old_key = ("crates/worth-query-ops/src/lib.rs", "reference", "IdempotencyKey")
    if counts[old_key]:
        counts[old_key] -= 1
        counts["crates/worth/src/prelude.rs", "reference", "IdempotencyKey"] += 1
    return counts


def previous_counts(root, rev):
    if git(root, "ls-tree", rev, "--", BASE):
        counts = inventory(git(root, "show", f"{rev}:{BASE}").decode())
        counts = relocate_reviewed_writes(relocate_host_handles(relocate_page_interests(counts)), root, rev)
        counts = relocate_host_surface_collapse(relocate_query_role_split(relocate_action_requests(counts)))
        return relocate_live_and_plan(relocate_plan_keys(counts, root, rev))
    # First landing: count only what was already in the target branch.
    archive = git(root, "archive", rev, "--", "crates/*/src/*.rs", "packages/*/src/*.rs")
    with tarfile.open(fileobj=io.BytesIO(archive)) as tree:
        ws = load(root, {m.name: tree.extractfile(m).read().decode("utf-8")
                         for m in tree if m.isfile()})
    return relocate_page_interests(Counter(key for key, _ in entries(ws)))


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
