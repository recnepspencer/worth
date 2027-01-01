"""Live ownership guard plants, each run in the self-test's scratch tree."""

SRC = "crates/worth-query-host/src/"
HOME = "crates/worth-home/src/"
ISSUE = "structural ownership: new dependency"


def plant(name, code):
    return name, None, {SRC + "ownership_probe.rs": code}, None, ISSUE


APP = "packages/bank-program/src/ownership_probe.rs"


def consumer(name, code):
    return name, None, {APP: code}, None, ISSUE


OWNERSHIP_CASES = [
    plant("internal action key", "fn issue(k: crate::IdempotencyKey) {}"),
    ("application frozen caller", None, {"packages/bank-program/src/nested/ownership_probe.rs":
     "fn extend(h: &Home) { h.drive_effects(); }"}, None, ISSUE),
    ("application internal report", None, {"packages/bank-program/src/ownership_probe.rs":
     "fn submit(core: &Core) { core.report(branch, reader, channel, seq, bytes, None)?; }"}, None, ISSUE),
    consumer("internal dirty callback", "fn listen(c: &Cursor) { c.on_dirty(f); }"),
    consumer("internal controller", "use worth_query_host::LiveStreamController;"),
    consumer("internal lease", "fn renew(h: &Home) { h.renew_lease(id); }"),
    consumer("subscription variant", "fn start() { Subscription::Keyed(key); }"),
    plant("internal reviewed caller", "fn act(s: &Session<P>) { s.act_reviewed(head, a, run); }"),
    plant("new relational subscription",
          "fn open(core: &Core) { core.rel.subscribe(branch, reader)?; }"),
    ("duplicate cursor subscription", SRC + "live/cursor.rs",
     "let subscription = Arc::new(core.rel.subscribe(branch, reader)?);",
     "core.rel.subscribe(branch, reader)?; let subscription = Arc::new(core.rel.subscribe(branch, reader)?);", ISSUE),
    ("sibling group publisher", None, {HOME + "ownership_probe.rs":
     "impl Home { fn extra(&self) { self.publish_group(pass, &lanes, group, wakes); } }"}, None, ISSUE),
    ("imported landing", None, {SRC + "write/ownership_probe.rs":
     "use super::act::landed;\nfn reply() { landed(core, (branch, actor), receipt, attempts)?; }"}, None, ISSUE),
    plant("schedule wake", "fn alarm(home: &Home) { home.next_wake(branch)?; }"),
    ("duplicate coverage audit", "crates/worth-query-runtime/src/core/backup.rs",
     "audit_publications(&self.chain)",
     "audit_publications(&self.chain)?; audit_publications(&self.chain)", ISSUE),
    ("sibling coverage audit", "crates/worth-query-runtime/src/core/backup.rs",
     "Ok(self.chain.point(inclusive)?)",
     "audit_publications(&self.chain)?; Ok(self.chain.point(inclusive)?)", ISSUE),
    plant("new caller", "fn extend(h: &Home) { h.drive_effects(); }"),
    plant("memo flight caller", "fn join(store: &MemoStore, k: Key) { MemoStore::acquire(store, k); }"),
    plant("cancellable memo flight caller", "fn join(store: &MemoStore, k: Key) { MemoStore::acquire(store, k, cancel); }"),
    plant("new daemon caller", "fn service(d: &mut Daemon) { d.pump(); }"),
    plant("bypass installed publication", "fn reply(r: Receipt) { CommitOutcome::Committed(r); }"),
    ("stale inventory entry", "tools/v2_guard_ownership.txt", "crates/", "gone/", "remove stale ownership"),
]

OWNERSHIP_CONTROLS = [
    ("application report", None, {"packages/bank-program/src/ownership_probe.rs":
     "fn submit(session: &Session<P>) { session.report(1, sample)?; Session::report(session, 2, sample)?; }"}, None, ISSUE),
    consumer("public reviewed action", "use worth_query_host::IdempotencyKey;\n"
             "fn issue(s: &Session<P>, k: IdempotencyKey) { s.plan_reviewed(head, k, req); }"),
    consumer("public keyed run", "fn issue(key: worth_query_host::IdempotencyKey) { s.act_keyed(key, req); }"),
    consumer("imported keyed run", "use worth_query_host::IdempotencyKey; fn issue(key: IdempotencyKey) { s.act_keyed(key, req); }"),
    plant("graph subscription", "fn observe(graph: &mut Graph) { graph.subscribe(node)?; }"),
    plant("generic graph wake", "fn arm(g: &Graph, w: &Waker) { w.arm(g.next_wake()); }"),
    plant("comments and labels", 'fn label() { /* drive_effects */ let _ = "EffectState"; }'),
]
