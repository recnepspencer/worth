"""Live ownership guard plants, each run in the self-test's scratch tree."""

SRC = "crates/worth-query-host/src/"
HOME = "crates/worth-relational/src/home/"
COLOR = "enum Color { Red, Green }\nstruct Job { color: Color }"
ISSUE = "structural ownership: new or changed"


def plant(name, code, other=None):
    files = {SRC + "ownership_probe.rs": code}
    if other:
        files[SRC + "ownership_probe_impl.rs"] = other
    return name, None, files, None, ISSUE


OWNERSHIP_CASES = [
    plant("new relational subscription",
          "fn open(core: &Core) { core.rel.subscribe(branch, reader)?; }"),
    ("duplicate cursor subscription", SRC + "live/cursor.rs",
     "let subscription = Arc::new(core.rel.subscribe(branch, reader)?);",
     "core.rel.subscribe(branch, reader)?; let subscription = Arc::new(core.rel.subscribe(branch, reader)?);", ISSUE),
    ("duplicate free subscription", SRC + "live/cursor.rs",
     "let subscription = core.rel.subscribe(branch, reader)?;",
     "core.rel.subscribe(branch, reader)?; let subscription = core.rel.subscribe(branch, reader)?;", ISSUE),
    ("sibling group publisher", None, {HOME + "ownership_probe.rs":
     "impl Home { fn extra(&self) { self.publish_group(pass, &lanes, group, wakes); } }"}, None, ISSUE),
    ("second group publication", HOME + "group.rs", "self.publish_group(pass, &lanes, group, wakes),",
     "{ self.publish_group(pass, &lanes, group, wakes); self.publish_group(pass, &lanes, group, wakes) }", ISSUE),
    ("imported landing", None, {SRC + "write/ownership_probe.rs":
     "use super::act::landed;\nfn reply() { landed(core, (branch, actor), receipt, attempts)?; }"}, None, ISSUE),
    ("application report", None, {"packages/bank-program/src/ownership_probe.rs":
     "fn submit(session: &Session<P>) { session.report(1, sample)?; }"}, None, ISSUE),
    plant("schedule wake", "fn alarm(home: &Home) { home.next_wake(branch)?; }"),
    ("first posture watcher skipped", HOME + "posture.rs", "watching != 0", "watching > 1", ISSUE),
    ("exactly due dispatch skipped", HOME + "driving.rs", "due > now", "due >= now", ISSUE),
    ("last schedule chosen", HOME + "schedules.rs", "Some(a.min(b))", "Some(a.max(b))", ISSUE),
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
    plant("unrelated phase names", COLOR,
          "impl Job { fn pump(&mut self) { if matches!(self.color, Color::Red) { "
          "self.color = Color::Green; self.send(); } } }"),
    plant("renamed phase action", COLOR,
          "impl Job { fn service(&mut self) { if matches!(self.color, Color::Red) { "
          "self.color = Color::Green; self.send(); } } }"),
    plant("separate phase update", COLOR,
          "impl Job { fn service(&mut self) { if matches!(self.color, Color::Red) { "
          "self.advance(); self.send(); } } fn advance(&mut self) { self.color = Color::Green; } }"),
    plant("helper moves and sends", COLOR,
          "impl Job { fn service(&mut self) { if matches!(self.color, Color::Red) { self.advance(); } } "
          "fn advance(&mut self) { self.color = Color::Green; self.send(); } }"),
    plant("projection pending check", "struct View { pending: Option<i64> }",
          "impl View { fn service(&mut self, now: i64) { if self.pending.is_some_and(|at| now < at) "
          "{ return; } self.pending = Some(self.refresh()); } }"),
    plant("renamed projection slot", "struct View { mark: Option<i64> }",
          "impl View { fn deliver(&mut self, now: i64) { if self.mark.is_some_and(|at| now < at) "
          "{ return; } self.mark = Some((self.compute)()); } }"),
    plant("renamed live retry decision", "struct View { initial: bool, again: bool }",
          "impl View { fn service(&mut self) { let first = take(&mut self.initial); "
          "let retrying = take(&mut self.again); if first || retrying { self.compute(); } } }"),
    plant("renamed replica reply timeout",
          "fn ask(route: &Route) { let (tx, rx) = sync_channel(1); "
          "if route.slot.is_some() { return; } route.slot = Some(tx); "
          "if rx.recv_timeout(delay).is_err() { route.slot = None; } }"),
    *[plant("split renewal " + field, f"struct Task {{ {field}: Timestamp }}",
            "impl Task { fn service(&self, now: Timestamp) { if now >= self." + field +
            " { self.renew(); } } fn arm(&mut self, next: Timestamp) { self." + field + " = next; } }")
      for field in ("expires", "until")],
    plant("expiry does not excuse renewal", "struct Task { until: Timestamp }",
          "impl Task { fn service(&self, now: Timestamp) { if now >= self.until { "
          "self.renew(); return Err(Error::Expired); } } }"),
    plant("independent reactor deadline", "fn run(poll: &mut mio::Poll) { let mut deadline = now(); "
          "loop { poll.poll(&mut events, Some(deadline - now()))?; "
          "if now() >= deadline { service(); deadline = next(); } } }"),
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
    plant("graph subscription", "fn observe(graph: &mut Graph) { graph.subscribe(node)?; }"),
    plant("tick wakes executor", "struct Adapter { deadline: Tick, wake: Waker }",
          "impl Adapter { fn service(&self, now: Tick) { if now >= self.deadline { self.wake.wake_by_ref(); } } }"),
    plant("socket physical timeout", "struct Socket { deadline: i64, inner: Stream }",
          "impl Socket { fn send(&self, now: i64) -> Result<(), Error> { "
          "if now >= self.deadline { return Err(Error::TimedOut); } self.inner.write(buf)?; Ok(()) } }"),
    plant("permit refusal", "struct Permit { deadline: Timestamp }",
          "impl Permit { fn check(&self, now: Timestamp) -> Result<(), Error> { "
          "if now >= self.deadline { return Err(Error::Expired); } Ok(()) } }"),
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


def check_removals(root):
    """Exercise the CI comparison against real Git trees with and without a ledger."""
    import tempfile
    from pathlib import Path
    import v2_guard_ownership as rule
    from v2_guard import Guard

    cut, page, daemon = HOME + "publish/cut.rs", SRC + "live/page.rs", "crates/worth-net/src/daemon.rs"
    source = {p: (root / p).read_text(encoding="utf-8") for p in (cut, page, daemon)}
    source["packages/bank-program/src/lib.rs"] = ""
    with tempfile.TemporaryDirectory() as folder:
        repo = Path(folder)
        rule.git(repo, "init", "-q")
        for path, text in source.items():
            (repo / path).parent.mkdir(parents=True, exist_ok=True)
            (repo / path).write_text(text, encoding="utf-8")
        rule.git(repo, "add", "crates", "packages")
        initial = rule.git(repo, "write-tree").decode().strip()
        before = [k for k, _ in rule.entries(rule.load(repo, source))]
        (repo / "tools").mkdir()
        (repo / rule.BASE).write_text("\n".join(before), encoding="utf-8")
        rule.git(repo, "add", rule.BASE)
        tracked = rule.git(repo, "write-tree").decode().strip()

        def accepts(rev, files, duplicate=False):
            guard, bodies = Guard(), {}
            after = [k for k, _ in rule.entries(rule.load(repo, files), bodies)]
            if duplicate:
                after.append(next(k for k in after if "Cut::accept " in k))
            rule.compare(guard, repo, rev, after, bodies)
            return not guard.errors

        def remove(path, part, replacement=""):
            assert part in source[path], part
            return {**source, path: source[path].replace(part, replacement, 1)}

        less = remove(cut, "CommitOutcome::Committed(receipt)", "receipt")
        added = {**source, SRC + "new.rs": "fn extra() { h.drive_effects(); }"}
        for rev in (initial, tracked):
            assert accepts(rev, source) and accepts(rev, less)
            assert not accepts(rev, added) and not accepts(rev, less, duplicate=True)
        assert accepts(tracked, remove(page, "retry: bool,"))
        assert accepts(tracked, remove(page, "pacer: Pacer,"))
        assert accepts(tracked, remove(daemon, ".drive_effects(driver.as_ref(), 1)\n"
                                       "                            .and_then(|_| ledger.next_due())", ".next_due()"))
        assert not accepts(tracked, remove(cut, "CommitOutcome::Committed(receipt)", "h.drive_effects()"))
        assert not accepts(tracked, {**less, cut: less[cut].replace("self.add(", "self.skip(")})
        assert not accepts(tracked, remove(cut, "self.add(", "self.skip("))
        assert not accepts(tracked, {**less, cut: less[cut].replace("fn accept<", "fn bypass<")})
        assert not accepts(tracked, {HOME + "other.rs": less[cut]})
        print("HELD ownership comparison against initial and tracked Git trees")
