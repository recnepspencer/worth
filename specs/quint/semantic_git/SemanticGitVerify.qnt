// -*- mode: Bluespec; -*-
/**
 * The Semantic Git protocol, bounded for Apalache: `quint verify` checks every
 * run of at most a few requests, where SemanticGit.qnt is simulated and tested.
 *
 * The same five owners are composed as in SemanticGit.qnt: every request is one
 * Store commit of `StoreDurability.qnt`, main and the personal workspace are each a
 * `ProductRefDurability.qnt` integrated by gesture across its barriers, a merge of
 * eco into main prepares WorkflowMerge at BeginCommit and publishes it at the seal,
 * and main's naming lineage is staged with the commit in `PersistentNaming.qnt`
 * and published at the seal. Crash, recovery and reopen apply or drop the one
 * staged commit in every owner with one choice.
 *
 * What is staged is the request's answer over a compact root (a few integers
 * per commit, a map over a fixed range of ids), and each request computes only
 * its own answer, so a symbolic step carries no request it did not take. Eco
 * is cut at genesis (WorkflowMerge starts forked), so a bounded run spends its
 * steps on the protocol: elevations, reverts, merges and fast-forwards, review
 * sessions and their compare-and-swap, protection epochs, forks under a revoked
 * grant, reader loans and reclamation, and naming changes.
 *
 * Its invariants are those of SemanticGit.qnt the protocol owns:
 * PublicationAtomic across all five owners, EmergencyElevationNeverPersists,
 * ForkGrantCeiling, DiffNonInterference, ProtectionAtCAS, NoOrphanedLease and
 * MergeSessionCompletesOnce. `SLICE` picks the requests a bounded run makes; the
 * three slices together make every request, each with all five owners and every
 * crash and recovery. `MUTANT` turns one rule off; each `Verify*` module below
 * names the invariant it loses, and `run_quint.py refute` checks Apalache finds
 * the violation.
 */
module SemanticGitVerify {
  const MUTANT: str
  // The requests a run may make: "merge" (edits, reverts, merges and
  // fast-forwards), "review" (protection, epochs and review sessions), "fork"
  // (forks, grants, leases, loans and the personal workspace), or "all". Every
  // slice composes all five owners and may crash and recover at any barrier.
  const SLICE: str

  import StoreDurability(MAX_COMMITS = 8) as Store from "./StoreDurability"
  import ProductRefDurability(MAX_REVISION = 4) as MainRef from "./ProductRefDurability"
  import ProductRefDurability(MAX_REVISION = 4) as WorkspaceRef from "./ProductRefDurability"
  import WorkflowMerge(CARRIES_WORKFLOWS = true, CHECKS_EVIDENCE = true,
    CHECKS_PROGRESS = true, CHECKS_PLACES = true, KEEPS_STAMPS = true,
    COMPARES_VALUES = true, REFUSES_UNPERFORMED = true) as Workflow
    from "../workflow_merge/WorkflowMerge"
  import PersistentNaming(NAMES = Set("n"), ROOT_NAME = "n", MAX_EVENTS = 4) as Naming
    from "../persistent_naming/PersistentNaming"

  // World commit ids 0..IDS-1.
  pure val IDS = 4
  pure val FORKS = Set(1, 2)
  pure val NOBODY = -1

  type Permit = { epoch: int, target: int, source: int }
  type Commit = {
    p0: int,
    // The second parent of a merge, NOBODY otherwise.
    p1: int,
    anc: Set[int],
    // `a` is shown to the restricted caller; `b` is a denied ReBAC subject and
    // `h` lies outside its predeclared scope.
    a: int, b: int, h: int,
    elevated: int,
    nameLive: int,
    grant: int,
  }
  // One movement of protected main, and what judged it.
  type Move = { path: str, permit: Permit, epochAt: int, from: int, source: int }
  type Session = {
    target: int, source: int, rev: int,
    // None | Open | Approved | Cancelled | Completed
    state: str,
    approval: Permit,
    cancelled: bool,
    completions: int,
  }
  type Fork = {
    made: bool,
    parent: int,
    // Active | Expiring | Expired
    lease: str,
    ceiling: bool,
    grantedAt: int,
    writeGrants: Set[int],
  }
  // What the Store's sealed root holds.
  type Git = {
    commits: int -> Commit,
    count: int,
    main: int,
    eco: int,
    protected: bool,
    epoch: int,
    moves: Set[Move],
    session: Session,
    forks: int -> Fork,
    segments: Set[int],
    mainRevision: int,
    wsRevision: int,
    merges: int,
    lineage: int,
    answered: int,
  }
  type Answer = { git: Git, reply: str, movesMain: bool, movesWs: bool, merges: bool }

  var git: Git
  // The answer whose commit the Store is writing, while `busy`.
  var staged: Answer
  var busy: bool
  var outcome: str
  // Reader loans: volatile, dropped by a reopen.
  var loans: int -> int

  pure val NOPERMIT: Permit = { epoch: -1, target: -1, source: -1 }
  pure val ROOT: Commit = { p0: NOBODY, p1: NOBODY, anc: Set(0), a: 0, b: 0, h: 0,
    elevated: 0, nameLive: 1, grant: 1 }
  pure val NOFORK: Fork = { made: false, parent: 0, lease: "Expired", ceiling: false,
    grantedAt: 0, writeGrants: Set() }
  pure val GENESIS: Git = {
    commits: 0.to(IDS - 1).mapBy(_ => ROOT),
    count: 1, main: 0, eco: 0, protected: false, epoch: 0, moves: Set(),
    session: { target: -1, source: -1, rev: 0, state: "None", approval: NOPERMIT,
      cancelled: false, completions: 0 },
    forks: FORKS.mapBy(_ => NOFORK),
    segments: Set(0),
    mainRevision: 0, wsRevision: 0, merges: 0, lineage: 1, answered: 0,
  }

  // Reading -----------------------------------------------------------------

  pure def at(g: Git, c: int): Commit = g.commits.get(c)
  pure def tipOf(g: Git, b: str): int = if (b == "main") g.main else g.eco
  pure def tip(g: Git, b: str): Commit = at(g, tipOf(g, b))
  pure def held(g: Git, c: int): bool = c >= 0 and c < g.count
  // Eco only takes single-parent edits. Its ancestors form a chain in
  // commit order, so the last common id is the unique maximal base.
  pure def base(g: Git, t: int, s: int): Commit = {
    val common = at(g, t).anc.intersect(at(g, s).anc)
    at(g, common.fold(0, (latest, c) => if (c > latest) c else latest))
  }

  pure def fieldOf(c: Commit, f: str): int =
    if (f == "a") c.a else if (f == "b") c.b else if (f == "h") c.h
    else if (f == "elevated") c.elevated else if (f == "nameLive") c.nameLive else c.grant

  // All projected fields are binary. If both change from the base, they
  // agree; otherwise the side that changed supplies the merged value.
  pure def merged(target: int, source: int, baseValue: int): int =
    if (target == baseValue) source else target

  // `reject_emergency_elevation` over the range a transfer brings.
  pure def carriesElevation(g: Git, t: int, s: int): bool =
    at(g, s).anc.exclude(at(g, t).anc).exists(c => at(g, c).elevated == 1)

  // Requests ----------------------------------------------------------------

  pure def answer(g: Git, reply: str): Answer =
    { git: { ...g, answered: g.answered + 1 }, reply: reply, movesMain: false, movesWs: false,
      merges: false }

  pure def record(g: Git, c: Commit): Git = { ...g, commits: g.commits.set(g.count, c), count: g.count + 1 }

  // Point branch `b` at `c`, recording how protected main moved.
  pure def move(g: Git, b: str, c: int, path: str, permit: Permit, source: int): Git =
    if (b == "main") { ...g, main: c, mainRevision: g.mainRevision + 1,
      moves: if (g.protected) g.moves.union(Set({ path: path, permit: permit, epochAt: g.epoch,
        from: g.main, source: source })) else g.moves }
    else { ...g, eco: c }

  pure def moved(g: Git, b: str, reply: str): Answer =
    { ...answer(g, reply), movesMain: b == "main" }

  pure def editAnswer(g: Git, b: str, change: str): Answer = {
    val t = tip(g, b)
    val c = { ...t, p0: tipOf(g, b), p1: NOBODY, anc: t.anc.union(Set(g.count)),
      a: if (change == "a") 1 - t.a else t.a,
      b: if (change == "b") 1 - t.b else t.b,
      h: if (change == "h") 1 - t.h else t.h,
      elevated: if (change == "elevate") 1 else t.elevated,
      nameLive: if (change == "split") 0 else if (change == "restore") 1 else t.nameLive,
      grant: if (change == "revoke") 0 else t.grant }
    if (b == "main" and g.protected and MUTANT != "M7a-integrate") answer(g, "DirectWriteForbidden")
    else moved(move(record(g, c), b, g.count, "edit", NOPERMIT, NOBODY), b, "Committed")
  }

  // Revert of `x`, a single-parent commit of `b`'s history.
  pure def revertAnswer(g: Git, b: str, x: int): Answer = {
    val X = at(g, x)
    val P = at(g, X.p0)
    val t = tip(g, b)
    val clean = Set("a", "b", "h", "elevated", "nameLive", "grant")
      .forall(f => fieldOf(X, f) == fieldOf(P, f) or fieldOf(t, f) == fieldOf(X, f))
    val c = { ...t, p0: tipOf(g, b), p1: NOBODY, anc: t.anc.union(Set(g.count)),
      a: if (X.a != P.a) P.a else t.a, b: if (X.b != P.b) P.b else t.b,
      h: if (X.h != P.h) P.h else t.h,
      elevated: if (X.elevated != P.elevated) P.elevated else t.elevated,
      nameLive: if (X.nameLive != P.nameLive) P.nameLive else t.nameLive,
      grant: if (X.grant != P.grant) P.grant else t.grant }
    if (b == "main" and g.protected and MUTANT != "M7a-revert") answer(g, "ProtectedBranch")
    else if (not(clean)) answer(g, "PatchConflict")
    else if (b == "main" and (X.elevated == 1 or P.elevated == 1) and MUTANT != "M14b")
      answer(g, "EmergencyElevationRefused")
    else moved(move(record(g, c), b, g.count, "revert", NOPERMIT, NOBODY), b, "Reverted")
  }

  // Publish eco into main, judged by `permit` when main is protected.
  pure def transfer(g: Git, permit: Permit, reviewed: bool): Answer = {
    val t = g.main
    val s = g.eco
    val T = at(g, t)
    val S = at(g, s)
    val B = base(g, t, s)
    if (T.anc.contains(s)) answer(g, "AlreadyCurrent")
    else if (g.protected and not(reviewed)) answer(g, "ReviewRequired")
    else if (carriesElevation(g, t, s) and MUTANT != "M14b") answer(g, "EmergencyElevationRefused")
    else if (S.anc.contains(t))
      { ...moved({ ...move(g, "main", s, "merge", permit, s), merges: g.merges + 1 }, "main",
          "FastForwarded"), merges: true }
    else {
      val c = { p0: t, p1: s, anc: T.anc.union(S.anc).union(Set(g.count)),
        a: merged(T.a, S.a, B.a), b: merged(T.b, S.b, B.b), h: merged(T.h, S.h, B.h),
        elevated: merged(T.elevated, S.elevated, B.elevated),
        nameLive: merged(T.nameLive, S.nameLive, B.nameLive),
        grant: merged(T.grant, S.grant, B.grant) }
      if (T.grant == 0 and T.grant != B.grant and S.b != B.b) answer(g, "RebacGrantStale")
      else { ...moved({ ...move(record(g, c), "main", g.count, "merge", permit, s),
          merges: g.merges + 1 }, "main", "Merged"), merges: true }
    }
  }

  pure def mergeAnswer(g: Git): Answer = transfer(g, NOPERMIT, false)

  // The `session_revision` compare-and-swap a resumer's step takes.
  pure def fresh(g: Git, rev: int): bool =
    (Set("Open", "Approved").contains(g.session.state)
      or (MUTANT == "PublishClosedSession" and g.session.state == "Cancelled"))
      and (rev == g.session.rev or MUTANT == "CAS")

  pure def advanced(g: Git, state: str): Git = { ...g, session: { ...g.session,
    rev: g.session.rev + 1, state: state,
    approval: if (state == "Approved") { epoch: g.epoch, target: g.session.target,
      source: g.session.source } else g.session.approval,
    cancelled: g.session.cancelled or state == "Cancelled" } }

  pure def proposeAnswer(g: Git): Answer = answer({ ...g, session: { target: g.main, source: g.eco,
    rev: g.session.rev + 1, state: "Open", approval: NOPERMIT, cancelled: false, completions: 0 } },
    "Proposed")

  pure def publishAnswer(g: Git, rev: int): Answer = {
    val s = g.session
    val reviewed = s.state == "Approved"
      and (s.approval.epoch == g.epoch or MUTANT == "M7c-policy-epoch")
      and s.approval.target == s.target and s.approval.source == s.source
    if (not(fresh(g, rev))) answer(g, "StaleSession")
    else if (g.main != s.target or g.eco != s.source) answer(g, "Moved")
    else {
      val done = transfer(g, if (s.state == "Approved") s.approval else NOPERMIT, reviewed)
      if (done.reply == "Merged" or done.reply == "FastForwarded")
        { ...done, git: { ...advanced(done.git, "Completed"),
          session: { ...advanced(done.git, "Completed").session, completions: s.completions + 1 } } }
      else done
    }
  }

  pure def stepAnswer(g: Git, kind: str, rev: int): Answer =
    if (not(fresh(g, rev))) answer(g, "StaleSession")
    else if (kind == "approve") answer(advanced(g, "Approved"), "Approved")
    else answer(advanced(g, "Cancelled"), "Cancelled")

  // A fork's chain: itself, its parent and production.
  pure def chain(g: Git, f: int): Set[int] =
    if (f == 0) Set(0) else Set(0, f, g.forks.get(f).parent)

  pure def descendants(g: Git, f: int): Set[int] =
    FORKS.filter(d => g.forks.get(d).made and d != f and chain(g, d).contains(f))

  pure def forkCeilings(g: Git, f: int): bool =
    chain(g, f).forall(x => x == 0 or g.forks.get(x).ceiling)

  pure def forkAnswer(g: Git, f: int, parent: int): Answer = {
    val ceiling = MUTANT == "ForkCeilingUnbound" or (tip(g, "main").grant == 1 and forkCeilings(g, parent))
    answer({ ...g, forks: g.forks.set(f, { made: true, parent: parent, lease: "Active",
      ceiling: ceiling, grantedAt: tip(g, "main").grant, writeGrants: Set() }),
      segments: g.segments.union(Set(f)) }, "Forked")
  }

  pure def forkWriteAnswer(g: Git, f: int): Answer = {
    val grant = tip(g, "main").grant
    val admitted = forkCeilings(g, f) and (grant == 1 or MUTANT == "ForkCeilingIgnoresLiveGrant")
    if (not(admitted)) answer(g, "ForkCeilingExceeded")
    else {
      val fk = g.forks.get(f)
      answer({ ...g, forks: g.forks.set(f, { ...fk, writeGrants: fk.writeGrants.union(Set(grant)) }) },
        "ForkWritten")
    }
  }

  pure def setLease(g: Git, f: int, lease: str): Git =
    { ...g, forks: g.forks.set(f, { ...g.forks.get(f), lease: lease }) }

  // The Store releases an ended fork's pin once no reader of it and no fork nested
  // in it remains. A mutant reads only the fork's own readers.
  pure def reclaimAnswer(g: Git, f: int, ls: int -> int): Answer =
    if (g.forks.get(f).lease == "Expiring" and ls.get(f) == 0
      and (MUTANT == "M3" or descendants(g, f).forall(d => g.forks.get(d).lease == "Expired")))
      answer({ ...setLease(g, f, "Expired"), segments: g.segments.exclude(Set(f)) }, "Released")
    else answer(g, "LeaseHeld")

  pure def workspaceAnswer(g: Git): Answer =
    { ...answer({ ...g, wsRevision: g.wsRevision + 1 }, "Committed"), movesWs: true }

  // The lineage a change of main's name publishes.
  pure def lineageOf(before: Commit, after: Commit, gen: int): List[Naming::Event] =
    if (before.nameLive == 1 and after.nameLive == 0) [Naming::retire("n")]
    else if (before.nameLive == 0 and after.nameLive == 1) [Naming::restore("n", gen)]
    else []

  // Composition -------------------------------------------------------------

  action othersUnchanged = all {
    Store::unchanged, MainRef::unchanged, WorkspaceRef::unchanged, Naming::unchanged,
    workflowUnchanged,
  }

  action workflowUnchanged = all {
    Workflow::durable' = Workflow::durable, Workflow::heads' = Workflow::heads,
    Workflow::cut' = Workflow::cut, Workflow::base' = Workflow::base,
    Workflow::clock' = Workflow::clock, Workflow::prepared' = Workflow::prepared,
    Workflow::ledger' = Workflow::ledger, Workflow::last' = Workflow::last,
  }

  // Genesis holds main and eco at the root: WorkflowMerge starts forked.
  action init = all {
    Store::init, MainRef::init, WorkspaceRef::init, Naming::init,
    Workflow::durable' = Workflow::BRANCHES.mapBy(_ => Workflow::ROOT.with("runs", Set())),
    Workflow::heads' = Workflow::BRANCHES.mapBy(_ => Workflow::ROOT.with("runs", Set())),
    Workflow::cut' = true, Workflow::base' = Workflow::ROOT, Workflow::clock' = 1,
    Workflow::prepared' = [], Workflow::ledger' = { stale: false, joined: false },
    Workflow::last' = "Fork",
    git' = GENESIS,
    staged' = answer(GENESIS, "none"),
    busy' = false,
    outcome' = "none",
    loans' = FORKS.mapBy(_ => 0),
  }

  val ready: bool = and { Store::Idle, not(busy) }

  // BeginCommit: the answer is staged under the commit lease, with the gesture of
  // each ProductRef it moves, the WorkflowMerge it prepares and the lineage of
  // main's name.
  action request(ans: Answer): bool = {
    val evs = lineageOf(tip(git, "main"), tip(ans.git, "main"), Naming::nextGen)
    all {
      ready,
      Store::BeginCommit,
      if (ans.movesMain) (if (MUTANT == "SplitsPublication") MainRef::Advance else MainRef::Fork)
      else MainRef::unchanged,
      if (ans.movesWs) WorkspaceRef::Fork else WorkspaceRef::unchanged,
      if (ans.merges) Workflow::PrepareMerge("main", "eco") else workflowUnchanged,
      if (MUTANT == "SplitsNamingLineage") Naming::Commit(evs) else Naming::Stage(evs),
      staged' = { ...ans, git: { ...ans.git, lineage: ans.git.lineage + evs.length() } },
      busy' = true,
      git' = git, outcome' = outcome, loans' = loans,
    }
  }

  action Flush: bool = all {
    Store::FlushJournal,
    if (MainRef::fork != MainRef::NONE and not(MainRef::Integrating)) MainRef::StageIntegrate
    else MainRef::unchanged,
    if (WorkspaceRef::fork != WorkspaceRef::NONE and not(WorkspaceRef::Integrating))
      WorkspaceRef::StageIntegrate
    else WorkspaceRef::unchanged,
    workflowUnchanged, Naming::unchanged,
    git' = git, staged' = staged, busy' = busy, outcome' = outcome, loans' = loans,
  }

  // Every owner's effect of the staged commit, as the seal or recovery applies it.
  action apply(reply: str): bool = all {
    git' = staged.git,
    staged' = staged,
    busy' = false,
    if (MainRef::Integrating) MainRef::FlushIntegrate else MainRef::unchanged,
    if (WorkspaceRef::Integrating) WorkspaceRef::FlushIntegrate else WorkspaceRef::unchanged,
    if (staged.merges) Workflow::PublishMerge else workflowUnchanged,
    Naming::Publish,
    outcome' = if (reply == "") staged.reply else reply,
    loans' = loans,
  }

  action Seal: bool = all { busy, Store::SealManifest, apply("") }

  action Crash: bool = all {
    Store::CrashKill,
    MainRef::unchanged, WorkspaceRef::unchanged, workflowUnchanged, Naming::unchanged,
    git' = git, staged' = staged, busy' = busy, outcome' = "Crashed", loans' = loans,
  }

  action BeginRecover: bool = all {
    Store::BeginRecover,
    MainRef::unchanged, WorkspaceRef::unchanged, workflowUnchanged, Naming::unchanged,
    git' = git, staged' = staged, busy' = busy, outcome' = outcome, loans' = loans,
  }

  // Recovery resolves the in-flight commit, and every owner with it.
  action Resolve(resolved: int): bool = {
    val applies = busy and Store::pendingWrite == "journal_flushed_pre_manifest"
      and resolved == Store::pendingTarget
    all {
      Store::AdvanceRecoverStage(resolved),
      if (applies) apply("ReplyLost")
      else all {
        git' = git, staged' = staged, busy' = false, outcome' = outcome, loans' = loans,
        MainRef::unchanged, WorkspaceRef::unchanged, workflowUnchanged, Naming::Drop,
      },
    }
  }

  // Reopen drops the reader loans, restarts both ProductRefs and WorkflowMerge,
  // and rebuilds the naming views from the lineage log.
  action Reopen: bool = all {
    Store::FinishRecover,
    MainRef::Restart, WorkspaceRef::Restart, Workflow::CrashAndReopen, Naming::Reopen,
    git' = git, staged' = staged, busy' = busy, outcome' = "Reopened", loans' = FORKS.mapBy(_ => 0),
  }

  action OpenLoan(f: int): bool = all {
    ready, git.forks.get(f).made, git.forks.get(f).lease == "Active",
    loans' = loans.set(f, loans.get(f) + 1),
    git' = git, staged' = staged, busy' = busy, outcome' = outcome, othersUnchanged,
  }

  action CloseLoan(f: int): bool = all {
    ready, loans.get(f) > 0,
    loans' = loans.set(f, loans.get(f) - 1),
    git' = git, staged' = staged, busy' = busy, outcome' = outcome, othersUnchanged,
  }

  pure def offers(part: str): bool = SLICE == "all" or SLICE == part

  pure val CHANGES: Set[str] =
    if (SLICE == "review") Set("a", "h", "elevate")
    else if (SLICE == "fork") Set("revoke", "split")
    else Set("a", "b", "h", "elevate", "split", "restore", "revoke")

  pure val REQUESTS = Set("edit")
    .union(if (offers("merge")) Set("revert", "merge") else Set())
    .union(if (offers("review")) Set("propose", "publish", "approve", "cancel", "protect", "policy") else Set())
    .union(if (offers("fork")) Set("fork", "write", "expire", "reclaim", "workspace") else Set())

  // Choose a request before composing its effects. Sharing the BeginCommit
  // transition keeps the symbolic checker from expanding a separate cross
  // product of owner moves for every request.
  action BeginRequest: bool = {
    nondet kind = oneOf(REQUESTS)
    nondet b = oneOf(Set("main", "eco"))
    nondet c = oneOf(CHANGES)
    nondet x = oneOf(1.to(IDS - 1))
    nondet rev = oneOf(1.to(3))
    nondet f = oneOf(FORKS)
    nondet p = oneOf(Set(0, 1))
    val fk = git.forks.get(f)
    val requestAllowed = if (kind == "edit")
      git.count < IDS and (c != "elevate" or b == "eco")
        and (not(Set("split", "restore", "revoke").contains(c)) or b == "main")
    else if (kind == "revert")
      git.count < IDS and held(git, x) and at(git, x).p1 == NOBODY and tip(git, b).anc.contains(x)
    else if (kind == "merge" or kind == "publish") git.count < IDS
    else if (kind == "protect") not(git.protected)
    else if (kind == "policy") git.protected
    else if (kind == "fork")
      not(fk.made) and p < f and (f == 1 or git.forks.get(1).made)
        and (p == 0 or git.forks.get(p).lease == "Active")
    else if (kind == "write" or kind == "expire") fk.made and fk.lease == "Active"
    else if (kind == "reclaim") fk.made
    else true
    all {
      requestAllowed,
      request(
        if (kind == "edit") editAnswer(git, b, c)
        else if (kind == "revert") revertAnswer(git, b, x)
        else if (kind == "merge") mergeAnswer(git)
        else if (kind == "propose") proposeAnswer(git)
        else if (kind == "publish") publishAnswer(git, rev)
        else if (kind == "approve" or kind == "cancel") stepAnswer(git, kind, rev)
        else if (kind == "protect") answer({ ...git, protected: true, epoch: git.epoch + 1 }, "Protected")
        else if (kind == "policy") answer({ ...git, epoch: git.epoch + 1 }, "PolicyChanged")
        else if (kind == "fork") forkAnswer(git, f, p)
        else if (kind == "write") forkWriteAnswer(git, f)
        else if (kind == "expire") answer(setLease(git, f, "Expiring"), "LeaseEnded")
        else if (kind == "reclaim") reclaimAnswer(git, f, loans)
        else workspaceAnswer(git)
      ),
    }
  }

  action barriers = any {
    Flush,
    Seal,
    Crash,
    BeginRecover,
    { nondet r = oneOf(Store::Resolutions) Resolve(r) },
    Reopen,
  }

  action step = any {
    BeginRequest,
    { nondet f = oneOf(FORKS) all { offers("fork"), OpenLoan(f) } },
    { nondet f = oneOf(FORKS) all { offers("fork"), CloseLoan(f) } },
    barriers,
  }

  // A focused publication check over two requests. Start by writing the side
  // or by retiring a name on main. Then merge the side or restore the name.
  // Every request can lose its reply or be dropped at any Store barrier.
  action publicationStep = any {
    { nondet change = oneOf(Set("a", "h", "elevate")) all {
      git.answered == 0, request(editAnswer(git, "eco", change)) } },
    all { git.answered == 0, request(editAnswer(git, "main", "split")) },
    all { git.answered == 1, git.eco != 0, request(mergeAnswer(git)) },
    all { git.answered == 1, tip(git, "main").nameLive == 0,
      request(editAnswer(git, "main", "restore")) },
    barriers,
  }

  // The fork pin and workspace ref share the Store protocol. Allow a loan
  // before the lease ends, a write after revocation, and an attempt to reclaim
  // before the loan drains. The Store may cut any of these requests.
  action custodyStep = {
    val fork = git.forks.get(1)
    any {
      all { git.answered == 0, request(forkAnswer(git, 1, 0)) },
      all { git.answered == 0, request(workspaceAnswer(git)) },
      all { git.answered == 1, fork.made, request(editAnswer(git, "main", "revoke")) },
      all { fork.made, fork.lease == "Active",
        request(answer(setLease(git, 1, "Expiring"), "LeaseEnded")) },
      all { fork.made, fork.lease == "Active", request(forkWriteAnswer(git, 1)) },
      all { fork.made, fork.lease == "Expiring", request(reclaimAnswer(git, 1, loans)) },
      OpenLoan(1),
      CloseLoan(1),
      barriers,
    }
  }

  // Invariants --------------------------------------------------------------

  // Every owner's effect of a commit reached its Store commit, so after any
  // crash the five owners agree.
  val PublicationAtomic: bool = (not(Store::crashed) and not(busy)) implies and {
    MainRef::durable == git.mainRevision,
    MainRef::live == MainRef::durable,
    WorkspaceRef::durable == git.wsRevision,
    Store::durableHead == git.answered,
    Workflow::clock == 1 + git.merges,
    Workflow::prepared == [],
    Naming::events.length() == git.lineage,
    Naming::live.get("n").alive == (tip(git, "main").nameLive == 1),
  }

  // Inv 17: no commit of main's history holds an emergency elevation.
  val EmergencyElevationNeverPersists: bool =
    tip(git, "main").anc.forall(c => at(git, c).elevated == 0)

  val ForkGrantCeiling: bool = FORKS.forall(f => {
    val fk = git.forks.get(f)
    fk.made implies and {
      fk.ceiling implies (fk.grantedAt == 1 and (fk.parent == 0 or git.forks.get(fk.parent).ceiling)),
      fk.writeGrants.subseteq(Set(1)),
      fk.writeGrants != Set() implies (fk.ceiling
        and (fk.parent == 0 or git.forks.get(fk.parent).ceiling)),
    }
  })

  // Inv 15: the scoped preview reads the whole Home, and must answer as the
  // visible projection alone decides.
  pure def scopedAnswer(g: Git, t: int, s: int): Set[str] = {
    val T = at(g, t)
    val S = at(g, s)
    val B = base(g, t, s)
    val current = if (MUTANT == "CurrentByRawTips") T.anc.contains(s)
      else T.anc.contains(s) or S.a == B.a
    val hiddenScope = T.h != B.h or S.h != B.h
    val hiddenSubject = T.b != B.b or S.b != B.b
    Set(if (current) "AlreadyCurrent"
        else if (MUTANT == "M6b" and hiddenScope) "DisclosureInsufficient" else "Preview")
      .union(if (not(current) and T.a != S.a) Set("a") else Set())
      .union(if (MUTANT == "M6a" and hiddenScope) Set("Withheld") else Set())
      .union(if (MUTANT == "M14a" and hiddenSubject) Set("b") else Set())
  }

  pure def disclosed(g: Git, t: int, s: int): Set[str] = {
    val vs = at(g, s).a
    if (base(g, t, s).a == vs) Set("AlreadyCurrent")
    else Set("Preview").union(if (at(g, t).a != vs) Set("a") else Set())
  }

  val DiffNonInterference: bool = and {
    scopedAnswer(git, git.main, git.eco) == disclosed(git, git.main, git.eco),
    scopedAnswer(git, git.eco, git.main) == disclosed(git, git.eco, git.main),
  }

  // Inv 13: protected main moves only by a reviewed transfer whose permit names
  // the epoch it moved in and the heads it joined.
  val ProtectionAtCAS: bool = git.moves.forall(m => and {
    m.path == "merge",
    m.permit.epoch == m.epochAt,
    m.permit.target == m.from,
    m.permit.source == m.source,
  })

  // Inv 10: no segment a live lease or an open reader loan reaches is reclaimed.
  val NoOrphanedLease: bool = FORKS.forall(f => {
    val fk = git.forks.get(f)
    (fk.made and (loans.get(f) > 0 or fk.lease != "Expired")) implies chain(git, f).subseteq(git.segments)
  })

  // Inv 14: a session completes at most once, and never once cancelled.
  val MergeSessionCompletesOnce: bool = and {
    git.session.completions <= 1,
    not(git.session.cancelled and git.session.completions > 0),
  }

  val owners: bool = and {
    Store::inv, MainRef::inv, WorkspaceRef::inv, Workflow::inv, Naming::inv,
  }

  val inv: bool = and {
    PublicationAtomic, EmergencyElevationNeverPersists, ForkGrantCeiling,
    DiffNonInterference, ProtectionAtCAS, NoOrphanedLease, MergeSessionCompletesOnce, owners,
  }

  // Scripted runs: the hard states of SemanticGit.qnt's runs, here. ----------

  run req(ans: bool): bool = ans.then(Flush).then(Seal).expect(MUTANT != "none" or inv)
  run edit(b: str, c: str): bool = req(request(editAnswer(git, b, c)))

  run elevationRevertedThenFastForwarded: bool = init
    .then(edit("eco", "elevate")).then(req(request(revertAnswer(git, "eco", 1))))
    .then(req(request(mergeAnswer(git))))
  run forkThenRevoked: bool = init.then(req(request(forkAnswer(git, 1, 0))))
    .then(edit("main", "revoke")).then(req(request(forkWriteAnswer(git, 1))))
  run hiddenOnlyEdit: bool = init.then(edit("eco", "h"))
  run cancelledThenPublished: bool = init.then(edit("eco", "a"))
    .then(req(request(proposeAnswer(git)))).then(req(request(stepAnswer(git, "cancel", 1))))
    .then(req(request(publishAnswer(git, 2))))
  run staleOpenSessionPublish: bool = init.then(edit("eco", "a"))
    .then(req(request(proposeAnswer(git)))).then(req(request(stepAnswer(git, "approve", 1))))
    .then(req(request(publishAnswer(git, 1))))
  run cutSplit: bool = init.then(request(editAnswer(git, "main", "split"))).then(Flush).then(Crash)
    .then(BeginRecover).then(Resolve(Store::durableHead)).then(Reopen)
}

module SemanticGitVerifySound {
  import SemanticGitVerify(MUTANT = "none", SLICE = "all").* from "./SemanticGitVerify"

  run elevationRevertedThenFastForwardedTest = elevationRevertedThenFastForwarded.expect(and {
    outcome == "EmergencyElevationRefused", git.main == 0, inv })
  run forkWriteBeyondRevokedGrantRefusedTest = forkThenRevoked.expect(and {
    outcome == "ForkCeilingExceeded", inv })
  run hiddenOnlyEditIsAlreadyCurrentTest = hiddenOnlyEdit.expect(and {
    scopedAnswer(git, git.main, git.eco) == Set("AlreadyCurrent"), inv })
  run cancelledSessionNeverCompletesTest = cancelledThenPublished.expect(and {
    outcome == "StaleSession", git.session.rev == 2, git.session.cancelled,
    git.session.completions == 0, inv })
  run staleOpenSessionCannotPublishTest = staleOpenSessionPublish.expect(and {
    outcome == "StaleSession", git.session.state == "Approved", git.session.completions == 0, inv })
  run cutSplitLeavesOwnersAgreedTest = cutSplit.expect(and { PublicationAtomic, inv })
}

// The bounded checks: `quint verify --invariant=inv --max-steps=8` on each slice
// covers every run of at most eight steps over its requests, every owner composed.
module SemanticGitVerifyMerge {
  import SemanticGitVerify(MUTANT = "none", SLICE = "merge").* from "./SemanticGitVerify"
}

module SemanticGitVerifyReview {
  import SemanticGitVerify(MUTANT = "none", SLICE = "review").* from "./SemanticGitVerify"
}

module SemanticGitVerifyFork {
  import SemanticGitVerify(MUTANT = "none", SLICE = "fork").* from "./SemanticGitVerify"
}

// Each module turns one rule off; `run_quint.py refute` checks `quint verify`
// finds the named invariant violated, and its run reaches the violation.
// The session mutants need four sealed requests (twelve steps) and are
// exercised by their deterministic runs.
module VerifyM14bPersistsElevation {
  import SemanticGitVerify(MUTANT = "M14b", SLICE = "merge").* from "./SemanticGitVerify"
  run killedTest = elevationRevertedThenFastForwarded.expect(not(EmergencyElevationNeverPersists))
}

module VerifyForkCeilingIgnoresLiveGrant {
  import SemanticGitVerify(MUTANT = "ForkCeilingIgnoresLiveGrant", SLICE = "fork").* from "./SemanticGitVerify"
  run killedTest = forkThenRevoked.expect(not(ForkGrantCeiling))
}

module VerifyCurrentByRawTips {
  import SemanticGitVerify(MUTANT = "CurrentByRawTips", SLICE = "merge").* from "./SemanticGitVerify"
  run killedTest = hiddenOnlyEdit.expect(not(DiffNonInterference))
}

module VerifySkipsSessionRevisionCas {
  import SemanticGitVerify(MUTANT = "CAS", SLICE = "review").* from "./SemanticGitVerify"
  run killedTest = staleOpenSessionPublish.expect(and {
    outcome == "FastForwarded", git.session.completions == 1 })
}

module VerifyAllowsCancelledSessionPublication {
  import SemanticGitVerify(MUTANT = "PublishClosedSession", SLICE = "review").* from "./SemanticGitVerify"
  run killedTest = cancelledThenPublished.expect(not(MergeSessionCompletesOnce))
}

module VerifySplitsNamingLineage {
  import SemanticGitVerify(MUTANT = "SplitsNamingLineage", SLICE = "merge").* from "./SemanticGitVerify"
  run killedTest = cutSplit.expect(not(PublicationAtomic))
}

module VerifySplitsPublication {
  import SemanticGitVerify(MUTANT = "SplitsPublication", SLICE = "merge").* from "./SemanticGitVerify"
}

module VerifyM7aIntegrate {
  import SemanticGitVerify(MUTANT = "M7a-integrate", SLICE = "review").* from "./SemanticGitVerify"
}

module VerifyM6aWithholdsByData {
  import SemanticGitVerify(MUTANT = "M6a", SLICE = "merge").* from "./SemanticGitVerify"
}
