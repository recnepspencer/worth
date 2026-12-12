"""Live ownership guard plants, each run in the self-test's scratch tree."""

SRC = "crates/worth-query-host/src/"
ISSUE = "structural ownership: new or changed"


def plant(name, code, other=None):
    files = {SRC + "ownership_probe.rs": code}
    if other:
        files[SRC + "ownership_probe_impl.rs"] = other
    return name, None, files, None, ISSUE


OWNERSHIP_CASES = [
    plant("new caller", "fn extend(h: &Home) { h.drive_effects(); }"),
    plant("memo flight caller", "fn join(store: &MemoStore, k: Key) { MemoStore::acquire(store, k); }"),
    plant("new daemon caller", "fn service(d: &mut Daemon) { d.pump(); }"),
    ("application caller", None, {"packages/bank-program/src/ownership_probe.rs":
     "fn install(h: &Home) { h.on_due_work(wake); }"}, None, ISSUE),
    plant("alias of a frozen owner", "use crate::KeyedOutcome as Verdict;"),
    ("changed transition", "crates/worth-relational/src/effects/record.rs",
     "    Pending,", "    Pending, Parked,", ISSUE),
    plant("renamed retained phases", "enum Step { Waiting, Done } struct Boxed { phase: Step }"),
    plant("retained phases in a map", "enum Stage { Queued, Done }",
          "struct Jobs { items: BTreeMap<u64, Stage> }"),
    plant("unrelated phase names", "enum Color { Red, Green }\nstruct Job { color: Color }",
          "impl Job { fn pump(&mut self) { if matches!(self.color, Color::Red) { "
          "self.color = Color::Green; self.send(); } } }"),
    plant("timer with renamed action", "struct Alarm { due: u64 }",
          "impl Alarm { fn service(&self, now: u64) { if now >= self.due { self.fire(); } } }"),
    plant("split boolean scheduler", "struct Mail { red: bool, blue: bool }",
          "impl Mail { fn poll(&mut self) { if self.red && !self.blue { self.send(); } } }"),
    plant("feature timer", "struct Monitor { due_at: u64 }",
          "impl Monitor { fn tick(&self, now: u64) { if now >= self.due_at { self.poll(); } } }"),
    plant("timer hidden in integer fields", "struct Meter { violet: i64 }",
          "impl Meter { fn advance(&mut self, now: i64) { if self.violet <= now { "
          "self.violet = now + 4; self.fire(); } } }"),
    plant("clock check outside the pump", "struct Clocked { next: i64 }",
          "impl Clocked { fn ready(&self, now: i64) -> bool { now >= self.next } "
          "fn poll(&self, now: i64) { if self.ready(now) { self.run(); } } }"),
    plant("split status bits", "struct Mail { red: bool, blue: bool }",
          "impl Mail { fn arm(&mut self) { self.blue = true; } "
          "fn poll(&self) { if self.red { self.send(); } } }"),
    plant("independent callbacks", "struct Bells { slots: Vec<Box<dyn Fn()>> }"),
    plant("graph wrapper with retry loop",
          "fn wake(graph: &Graph) { while graph.pending() { peer.wait_timeout(delay); } }"),
    plant("separate progress ledger",
          "fn record(progress: u64, expires_at: u64) { table.insert(progress, expires_at); }"),
    plant("new durable cluster", "system_clusters! { Other = 32 => Home, Raw, Authored, Unchecked, NoEntity, Inert; }"),
    plant("bypass installed publication", "fn reply(r: Receipt) { CommitOutcome::Committed(r); }"),
    ("stale inventory entry", "tools/v2_guard_ownership.txt", "crates/", "gone/", "remove stale ownership"),
]

OWNERSHIP_CONTROLS = [
    plant("physical driver and wake adapter",
          "fn flush(media: &Media, wake: &Waker) { media.sync(); wake.wake(); }"),
    plant("partial writes and credit",
          "struct Socket { offset: usize, credit: usize, deadline: i64 } "
          "impl Socket { fn flush(&mut self, now: i64) { if self.credit > 0 { "
          "self.offset += self.write(); self.deadline = now + 4; } } }"),
    plant("generic graph wake", "fn arm(g: &Graph, w: &Waker) { w.arm(g.next_wake()); }"),
    plant("wire and local parser",
          "enum Frame { Pending, Ready } fn parse() -> Frame { Frame::Pending }"),
    plant("comments and labels", 'fn label() { /* drive_effects */ let _ = "EffectState"; }'),
]
