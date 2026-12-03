// -*- mode: Bluespec; -*-
/**
 * Semantic Git: World merge history, the Relational receipts it projects onto,
 * and the branch, fork and review lifecycle around it, composed with the owners
 * it publishes through.
 *
 * Replaces specs/tla/semantic_git/SemanticGit.tla (README.md there records the
 * migration). Every request a Home answers, a refusal included, is one Store commit
 * of `StoreDurability.qnt`: the request stages its whole effect, the WAL barrier
 * flushes it, and the manifest seal publishes it and delivers the reply. The shared
 * actions of milestones/semantic-git.md §9.4 bind the other owners to those
 * barriers:
 *
 *   - PublishMergeCommit (`Publish`): one Store commit carries the World
 *     `MergeParents`, the Relational receipt, the protection permit and epoch, the
 *     ReBAC, custody and program checks, the causal recomputation and footprint
 *     delta, the terminal session state, the audit event, the naming lineage
 *     (`PersistentNaming` stages it at BeginCommit and publishes it at the seal) and the
 *     ProductRef gesture (`MainRef` Fork at BeginCommit, StageIntegrate at the WAL
 *     barrier, FlushIntegrate at the seal). Between main and eco it also prepares
 *     WorkflowMerge at BeginCommit and publishes it at the seal.
 *   - PublishForkPin and ExpireForkLease (`ForkEnvironment`, `ExpireForkLease`,
 *     `Reclaim`): a fork's root capture and pin are one commit; a segment is
 *     reclaimed only once no reader loan of the fork or any nested descendant
 *     can reach it.
 *   - ImportAndPromoteFork and ExportImportArchive (`Promote`, `RecoverPromotion`,
 *     `ImportArchive`): the destination owns the imported closure and its parent
 *     edges in the same commit that settles the reference and records the
 *     PromotionKey fate; an archive is admitted only with its digest and epoch.
 *   - RetireBranchRef (`Retire`): World's retirement path, judged by
 *     `forbid_delete` and the protection epoch apart from merge publication.
 *   - CrashAndReopen (`Crash`, `BeginRecover`, `Resolve`, `Reopen`): the Store
 *     resolves its in-flight commit to either side of the indeterminate barrier and
 *     every owner applies or drops its staged effects with that one choice; reopen
 *     drops volatile state (reader loans, resumer views, the derived naming index,
 *     dry-run staging, the prepared workflow merge, the staged lineage), restarts both
 *     ProductRefs, replays PersistentNaming's log and rebuilds the naming index from
 *     the lineage it reads back.
 *
 * EraseAndMerge and Inv 19 are forward compatibility: WORTH has no record erasure
 * yet, so nothing here erases.
 *
 * `MUTANT` names the one rule a mutant turns off ("none" for the sound model).
 * SemanticGitMutants.qnt instantiates each and names the invariant it loses.
 */
module SemanticGit {
  const MUTANT: str
  // World commits a run may create, the root included.
  const MAX_COMMITS: int

  import StoreDurability(MAX_COMMITS = 64) as Store from "./StoreDurability"
  import ProductRefDurability(MAX_REVISION = 12) as MainRef from "./ProductRefDurability"
  import ProductRefDurability(MAX_REVISION = 12) as WorkspaceRef from "./ProductRefDurability"
  import WorkflowMerge(CARRIES_WORKFLOWS = true, CHECKS_EVIDENCE = true,
    CHECKS_PROGRESS = true, CHECKS_PLACES = true, KEEPS_STAMPS = true,
    COMPARES_VALUES = true, REFUSES_UNPERFORMED = true) as Workflow
    from "../workflow_merge/WorkflowMerge"
  import PersistentNaming(NAMES = Set("n"), ROOT_NAME = "n", MAX_EVENTS = 16) as Naming
    from "../persistent_naming/PersistentNaming"

  pure val SHARED = Set("main", "eco")
  pure val RESUMERS = Set("r1", "r2")
  pure val FORKS = Set(1, 2)
  pure val KEYS = Set(1, 2)
  pure val NOBODY = -1
  // Fields a merge reconciles one by one. Integers stand for booleans.
  pure val FIELDS = Set("a", "b", "h", "nameLive", "nameValue", "owner", "child",
    "grant", "elevated", "dispatching")

  // A counter event: who authored it, its idempotency key, its signed weight, and
  // the event it compensates (NOBODY unless it compensates one).
  type Event = { origin: int, key: int, weight: int, of: int }
  // What a movement was judged by: the protection epoch and the heads a review or
  // packet bound.
  type Permit = { epoch: int, target: int, source: int }
  type Transfer = { target: int, source: int }
  type Commit = {
    parents: List[int],
    // Every ancestor, itself included, and its first-parent chain.
    anc: Set[int],
    fp: Set[int],
    selected: int,
    // Authored fields: `b` belongs to a ReBAC subject the restricted principal is
    // denied, and `h` lies outside the restricted predeclared scope.
    a: int, b: int, h: int,
    counter: int,
    events: Set[Event],
    // The events this commit introduced.
    own: Set[Event],
    // A derived output a + b, and the output of the conditional arm active while a
    // is 1.
    derived: int,
    arm: int,
    // A structural parent record and its child (-1 when gone).
    owner: int,
    child: int,
    // The persistent name: whether its lineage is live, and its value.
    nameLive: int,
    nameValue: int,
    grant: int,
    elevated: int,
    program: int,
    dispatching: int,
    effect: int,
    // How it moved its branch: root, edit, merge, pick, revert, reapply, import (a
    // promoted fork's closure), promote, archive, personal.
    path: str,
    bases: Set[int],
    guarded: bool,
    permit: Permit,
    epochAt: int,
    reverts: int,
    digest: int,
  }
  type Session = {
    from: str,
    target: int,
    source: int,
    rev: int,
    // Open | Approved | Cancelled | Completed
    state: str,
    approved: bool,
    approval: Permit,
    cancelled: bool,
    completions: int,
  }
  type Fork = {
    // 0 is production; otherwise the fork it was forked from.
    parent: int,
    at: int,
    // Active | Expiring | Expired
    lease: str,
    sandboxed: bool,
    inherited: bool,
    // What its origin granted: the live production grant and the parent fork's
    // ceiling when it was forked, and the production grant it read.
    ceiling: bool,
    grantedAt: int,
    forkerGrantedAt: bool,
    // The grant evidence recorded when a write was admitted.
    writeGrant: int,
    writeForkers: Set[int],
    discarded: bool,
    delta: int,
  }
  type NameView = { live: int, value: int }
  // What the Store's sealed root holds.
  type Git = {
    commits: int -> Commit,
    receipts: int -> List[int],
    fastForwards: Set[Transfer],
    refs: str -> int,
    held: str -> Set[int],
    undone: str -> Set[int],
    retired: Set[str],
    protected: bool,
    epoch: int,
    sessions: str -> Session,
    fates: int -> int,
    imports: int -> int,
    settlements: int -> int,
    forks: int -> Fork,
    liveForkers: Set[int],
    segments: Set[int],
    dryRun: str,
    ws: List[int],
    wsAt: int,
    wsPins: Store::PinnedRoots,
    wsProtected: bool,
    mainRevision: int,
    wsRevision: int,
    indexCheckpoint: str -> NameView,
    footprint: str -> int,
    times: List[int],
    audit: int,
    answered: int,
    // Lineage events main's name has published (`PersistentNaming`'s log length).
    lineage: int,
  }
  type Packet = { sharedFrontier: bool, made: bool, target: int, source: int, epoch: int, digest: int }
  // A request's whole effect, staged in one Store commit.
  type Answer = {
    git: Git,
    reply: str,
    into: str,
    from: str,
    moves: Set[str],
    // none | merge | fork: what WorkflowMerge does with this commit.
    workflow: str,
    tags: Set[str],
  }
  type Seen = { into: str, rev: int, state: str }

  var git: Git
  // The commit the Store is writing, at most one.
  var staged: List[Answer]
  // The last reply a caller received.
  var outcome: str
  var seen: str -> Seen
  var loans: int -> int
  var nameIndex: str -> NameView
  var staging: bool
  var bundle: Packet
  // Provider spy: every outbound dispatch, by who sent it.
  var provider: Set[str]
  // Milestones a run reached, for the non-vacuity witnesses.
  var reached: Set[str]

  // Pure reading ------------------------------------------------------------

  pure val NOPERMIT: Permit = { epoch: -1, target: -1, source: -1 }
  pure val NOPACKET: Packet = { sharedFrontier: false, made: false, target: -1, source: -1, epoch: -1, digest: -1 }
  pure val LOST: NameView = { live: -1, value: -1 }

  pure def has(g: Git, c: int): bool = g.commits.keys().contains(c)
  pure def at(g: Git, c: int): Commit = g.commits.get(c)

  // The inherited checkpoint target reaches back from the immutable fork
  // point on primary edges. A merge's side parent grants no inherited head.
  pure def forkInherits(g: Git, forkPoint: int, target: int): bool =
    has(g, forkPoint) and has(g, target) and at(g, forkPoint).fp.contains(target)

  pure def live(g: Git, b: str): bool = g.refs.keys().contains(b) and not(g.retired.contains(b))
  pure def tip(g: Git, b: str): Commit = g.commits.get(g.refs.get(b))
  pure def nextId(g: Git): int = g.commits.keys().size()
  pure def nextRelational(g: Git): int = g.receipts.keys().size()
  pure def sum(es: Set[Event]): int = es.fold(0, (total, e) => total + e.weight)
  pure def scan(c: Commit): int = (if (c.a > 0) 1 else 0) + (if (c.b > 0) 1 else 0)
  pure def view(c: Commit): NameView =
    { live: c.nameLive, value: if (c.nameLive == 1) c.nameValue else 0 }
  pure def folds(g: Git): str -> NameView =
    g.refs.keys().mapBy(b => view(g.commits.get(g.refs.get(b))))
  pure def replayNames(g: Git, events: List[Naming::Event]): str -> NameView = {
    val holder = Naming::replay(events).get("n")
    folds(g).set("main", { live: if (holder.alive) 1 else 0,
      value: if (holder.alive) holder.value else 0 })
  }
  pure def digestOf(target: int, source: int, epoch: int): int =
    target * 256 + source * 16 + epoch
  pure def minimum(s: Set[int]): int = s.fold(1000, (m, x) => if (x < m) x else m)
  pure def parentSet(g: Git, c: int): Set[int] =
    at(g, c).parents.foldl(Set(), (s, p) => if (has(g, p)) s.union(Set(p)) else s)

  pure def fieldOf(c: Commit, f: str): int =
    if (f == "a") c.a else if (f == "b") c.b else if (f == "h") c.h
    else if (f == "nameLive") c.nameLive else if (f == "nameValue") c.nameValue
    else if (f == "owner") c.owner else if (f == "child") c.child
    else if (f == "grant") c.grant else if (f == "elevated") c.elevated
    else c.dispatching

  pure def setField(c: Commit, f: str, v: int): Commit =
    if (f == "a") { ...c, a: v } else if (f == "b") { ...c, b: v }
    else if (f == "h") { ...c, h: v }
    else if (f == "nameLive") { ...c, nameLive: v } else if (f == "nameValue") { ...c, nameValue: v }
    else if (f == "owner") { ...c, owner: v } else if (f == "child") { ...c, child: v }
    else if (f == "grant") { ...c, grant: v } else if (f == "elevated") { ...c, elevated: v }
    else { ...c, dispatching: v }

  // Maximal elements of a set of commits under the kernel's ancestry.
  pure def maximal(g: Git, common: Set[int]): Set[int] =
    common.filter(x => not(common.exists(y => y != x and at(g, y).anc.contains(x))))

  // `maximal_common_ancestors`.
  pure def mergeBases(g: Git, t: int, s: int): Set[int] =
    maximal(g, at(g, t).anc.intersect(at(g, s).anc))

  // The bases a merge reconciles a field against. A mutant reads one of them.
  pure def consulted(bases: Set[int]): Set[int] =
    if (MUTANT == "M2") Set(minimum(bases)) else bases

  type FieldResult = { ok: bool, v: int }

  // Three-way reconciliation of one field against every base.
  pure def fieldMerge(tv: int, sv: int, bvs: Set[int]): FieldResult =
    if (tv == sv) { ok: true, v: tv }
    else if (bvs.size() != 1) { ok: false, v: tv }
    else if (bvs.contains(tv)) { ok: true, v: sv }
    else if (bvs.contains(sv)) { ok: true, v: tv }
    else { ok: false, v: tv }

  pure def baseValues(g: Git, f: str, bases: Set[int]): Set[int] =
    bases.map(x => fieldOf(at(g, x), f))

  pure def changedSince(g: Git, c: Commit, f: str, bases: Set[int]): bool =
    not(baseValues(g, f, bases) == Set(fieldOf(c, f)))

  type Merge = { ok: bool, why: str, commit: Commit }

  // `reject_emergency_elevation`: a transfer onto main refuses when any commit it
  // brings holds an emergency elevation, as rebac_merge_gate.rs and
  // RebacMergeSoundness.lean refuse an incoming edge that carries one. The tip
  // alone is not enough: an elevation reverted on its branch still rides in the
  // range a fast-forward or merge publishes.
  pure def carriesElevation(g: Git, t: int, s: int): bool =
    at(g, s).anc.exclude(at(g, t).anc).exists(c => at(g, c).elevated == 1)

  // Everything a merge decides about its records, before workflows.
  pure def custodyRefusal(target: Commit, source: Commit): str =
    if (target.program != source.program and MUTANT != "M17a") "ProgramVersionMismatch"
    else if ((target.dispatching == 1 or source.dispatching == 1) and MUTANT != "M17b")
      "ExternalDispatchUnsettled"
    else ""

  pure def reconcile(g: Git, into: str, t: int, s: int, id: int, rel: int): Merge = {
    val T = at(g, t)
    val S = at(g, s)
    val bases = mergeBases(g, t, s)
    val read = consulted(bases)
    val results = FIELDS.mapBy(f => fieldMerge(fieldOf(T, f), fieldOf(S, f), baseValues(g, f, read)))
    val splitT = T.nameLive == 0 and changedSince(g, T, "nameLive", read)
    val splitS = S.nameLive == 0 and changedSince(g, S, "nameLive", read)
    val naming = (splitT and changedSince(g, S, "nameValue", read))
      or (splitS and changedSince(g, T, "nameValue", read))
    val deletedT = T.owner == 0 and changedSince(g, T, "owner", read)
    val deletedS = S.owner == 0 and changedSince(g, S, "owner", read)
    val orphaning = (deletedT and S.owner == 1 and changedSince(g, S, "child", read))
      or (deletedS and T.owner == 1 and changedSince(g, T, "child", read))
    val revoked = T.grant == 0 and changedSince(g, T, "grant", read)
    val stale = revoked and changedSince(g, S, "b", read)
    // A mutant resolves a naming conflict by the raw authored value.
    val rawName = MUTANT == "M12a" and naming
    val fieldsOk = FIELDS.forall(f => results.get(f).ok
      or (rawName and (f == "nameLive" or f == "nameValue"))
      or (MUTANT == "M18a" and orphaning and (f == "owner" or f == "child")))
    val events =
      if (MUTANT == "M1b")
        T.events.union(S.events.filter(e => not(T.events.exists(x => x.key == e.key))))
      else T.events.union(S.events)
    val merged0 = FIELDS.fold(T, (c, f) =>
      if (rawName and f == "nameLive") setField(c, f, 1)
      else if (rawName and f == "nameValue") setField(c, f, if (T.nameValue > S.nameValue) T.nameValue else S.nameValue)
      else if (MUTANT == "M18a" and orphaning and f == "owner") setField(c, f, if (deletedT or deletedS) 0 else 1)
      else if (MUTANT == "M18a" and orphaning and f == "child") setField(c, f, if (T.child > S.child) T.child else S.child)
      else setField(c, f, results.get(f).v))
    val counters = read.map(x => at(g, x).counter)
    val counter = if (MUTANT == "M1a") fieldMerge(T.counter, S.counter, counters).v else sum(events)
    val deriveds = read.map(x => at(g, x).derived)
    val derived =
      if (MUTANT == "M15a") fieldMerge(T.derived, S.derived, deriveds).v
      else merged0.a + merged0.b
    val arm = if (MUTANT == "M15b") T.arm else (if (merged0.a == 1) 1 else 0)
    val merged = { ...merged0,
      parents: [t, s],
      anc: T.anc.union(S.anc).union(Set(id)),
      fp: T.fp.union(Set(id)),
      selected: rel,
      counter: counter,
      events: events,
      own: Set(),
      derived: derived,
      arm: arm,
      effect: 0,
      path: "merge",
      bases: bases,
      reverts: NOBODY,
      digest: 0,
    }
    val why =
      if (naming and MUTANT != "M12a") "NamingConflict"
      else if (orphaning and MUTANT != "M18a") "ModifyDelete"
      else if (stale and MUTANT != "M14c") "RebacGrantStale"
      else if (not(fieldsOk)) "BothModified"
      else if (into == "main" and carriesElevation(g, t, s) and MUTANT != "M14b") "EmergencyElevationRefused"
      else "Merged"
    { ok: why == "Merged", why: why, commit: merged }
  }

  // Record a new World commit, and a new Relational commit unless it selects its
  // parent's.
  pure def record(g: Git, c: Commit, fresh: bool, receipt: List[int]): Git = {
    val id = nextId(g)
    if (fresh) { ...g,
      commits: g.commits.put(id, c),
      receipts: g.receipts.put(nextRelational(g), receipt),
    } else { ...g, commits: g.commits.put(id, c) }
  }

  // `ReceiptParents::from_world_parents`.
  pure def fromWorldParents(mainline: int, source: int): List[int] =
    if (mainline == source) [mainline] else [mainline, source]

  // Move a branch, keeping the maintained footprint index current.
  pure def move(g: Git, b: str, c: int, maintained: bool): Git = { ...g,
    refs: g.refs.set(b, c),
    held: g.held.set(b, g.held.get(b).union(Set(c))),
    footprint: if (maintained) g.footprint.set(b, scan(g.commits.get(c))) else g.footprint,
    mainRevision: if (b == "main") g.mainRevision + 1 else g.mainRevision,
  }

  pure def audited(g: Git, emitted: bool): Git = { ...g,
    audit: if (emitted) g.audit + 1 else g.audit,
    answered: g.answered + 1,
  }

  pure def answer(g: Git, reply: str): Answer =
    { git: audited(g, MUTANT != "M19b"), reply: reply, into: "", from: "",
      moves: Set(), workflow: "none", tags: Set(reply) }

  // A commit one branch's head carries forward with one change.
  pure def child(g: Git, b: str, id: int): Commit = { ...tip(g, b),
    parents: [g.refs.get(b)],
    anc: tip(g, b).anc.union(Set(id)),
    fp: tip(g, b).fp.union(Set(id)),
    own: Set(),
    effect: 0,
    path: "edit",
    bases: Set(),
    guarded: false,
    permit: NOPERMIT,
    epochAt: g.epoch,
    reverts: NOBODY,
    digest: 0,
  }

  pure def derive(c: Commit): Commit =
    { ...c, derived: c.a + c.b, arm: if (c.a == 1) 1 else 0, counter: sum(c.events) }

  // One authored change: a field set to `value`, a shipment under `value` as key,
  // or a lifecycle change of a record.
  pure def edited(g: Git, b: str, change: str, value: int, id: int): Commit = {
    val c = child(g, b, id)
    val movement = { origin: id, key: value, weight: if (change == "ship") -1 else value, of: NOBODY }
    derive(
      if (change == "a") { ...c, a: value }
      else if (change == "b") { ...c, b: value }
      else if (change == "h") { ...c, h: value }
      else if (change == "ship" or change == "receive")
        { ...c, events: c.events.union(Set(movement)), own: Set(movement) }
      else if (change == "split") { ...c, nameLive: 0 }
      else if (change == "amend") { ...c, nameValue: c.nameValue + 1 }
      else if (change == "delete") { ...c, owner: 0, child: -1 }
      else if (change == "child") { ...c, child: c.child + 1 }
      else if (change == "revoke") { ...c, grant: 0 }
      else if (change == "elevate") { ...c, elevated: 1 }
      else if (change == "upgrade") { ...c, program: c.program + 1 }
      else if (change == "stage") { ...c, dispatching: 1 }
      else if (change == "settle") { ...c, dispatching: 0, effect: 1 }
      else c)
  }

  pure def admissible(g: Git, b: str, change: str): bool = {
    val t = tip(g, b)
    if (change == "split" or change == "amend") t.nameLive == 1
    else if (change == "delete") t.owner == 1
    else if (change == "child") t.owner == 1
    else if (change == "b") t.grant == 1
    else if (change == "revoke") t.grant == 1
    else if (change == "elevate") b == "eco" and t.elevated == 0
    else if (change == "stage") b == "main" and t.dispatching == 0
    else if (change == "settle") b == "main" and t.dispatching == 1
    else true
  }

  // Requests ----------------------------------------------------------------

  pure def guardedMain(g: Git, b: str): bool = b == "main" and g.protected

  pure def editAnswer(g: Git, b: str, change: str, value: int): Answer = {
    val id = nextId(g)
    if (guardedMain(g, b) and MUTANT != "M7a-integrate") answer(g, "DirectWriteForbidden")
    else {
      val c = { ...edited(g, b, change, value, id), guarded: guardedMain(g, b) }
      val fresh = change != "other"
      val rel = if (fresh) nextRelational(g) else tip(g, b).selected
      val recorded = record(g, { ...c, selected: rel }, fresh, [tip(g, b).selected])
      { ...answer(move(recorded, b, id, true), "Committed"),
        into: b, moves: if (b == "main") Set("main") else Set(),
        tags: Set("Committed") }
    }
  }

  // Propose a merge of `from` into `into`; the proposer reads the new revision.
  pure def proposeAnswer(g: Git, into: str, from: str): Answer = {
    val old = if (g.sessions.keys().contains(into)) g.sessions.get(into)
      else { from: from, target: -1, source: -1, rev: 0, state: "Completed", approved: false,
             approval: NOPERMIT, cancelled: false, completions: 0 }
    val keeps = MUTANT == "M7c-review-digest" and old.approved and old.state != "Completed"
    val session = { from: from, target: g.refs.get(into), source: g.refs.get(from),
      rev: old.rev + 1, state: if (keeps) "Approved" else "Open", approved: keeps,
      approval: if (keeps) old.approval else NOPERMIT, cancelled: false, completions: 0 }
    { ...answer({ ...g, sessions: g.sessions.put(into, session) }, "Proposed"),
      into: into, from: from }
  }

  pure def session(g: Git, into: str): Session = g.sessions.get(into)

  // The `session_revision` compare-and-swap a resumer's step takes.
  pure def current(g: Git, who: str, into: str, s: Seen): bool =
    s.into == into and g.sessions.keys().contains(into)
      and (s.rev == session(g, into).rev or MUTANT == "CAS")

  pure def advanced(g: Git, into: str, state: str, approval: Permit): Git = {
    val s = session(g, into)
    { ...g, sessions: g.sessions.set(into, { ...s, rev: s.rev + 1, state: state,
      approved: state == "Approved" or (s.approved and state != "Cancelled"),
      approval: if (state == "Approved") approval else s.approval,
      cancelled: s.cancelled or state == "Cancelled" }) }
  }

  pure def approveAnswer(g: Git, into: str): Answer = {
    val s = session(g, into)
    answer(advanced(g, into, "Approved", { epoch: g.epoch, target: s.target, source: s.source }),
      "Approved")
  }

  pure def cancelAnswer(g: Git, into: str): Answer =
    answer(advanced(g, into, "Cancelled", NOPERMIT), "Cancelled")

  // `classify_ancestry` and every gate a merge publication passes.
  pure def publishAnswer(g: Git, into: str): Answer = {
    val s = session(g, into)
    val id = nextId(g)
    val t = g.refs.get(into)
    val undone = g.undone.get(into).contains(s.source)
    val reviewed = s.approved
      and (s.approval.epoch == g.epoch or MUTANT == "M7c-policy-epoch")
      and ((s.approval.target == s.target and s.approval.source == s.source)
        or MUTANT == "M7c-review-digest")
    val permit = if (s.approved) s.approval else NOPERMIT
    val custody = custodyRefusal(at(g, t), at(g, s.source))
    if (t != s.target) answer(g, "Moved")
    else if (undone and MUTANT != "AncestryBeforeUndone") answer(g, "PreviouslyUndoneMerge")
    else if (custody != "") answer(g, custody)
    else if (at(g, t).anc.contains(s.source))
      { ...answer(g, "AlreadyCurrent"),
        tags: if (undone) Set("AlreadyCurrent", "AlreadyCurrentAfterUndo") else Set("AlreadyCurrent") }
    else if (guardedMain(g, into) and not(reviewed)) answer(g, "ReviewRequired")
    else if (at(g, s.source).fp.contains(t)
      or (MUTANT == "M8" and at(g, s.source).anc.contains(t))) {
      if (into == "main" and carriesElevation(g, t, s.source) and MUTANT != "M14b")
        answer(g, "EmergencyElevationRefused")
      else {
        val done = { ...g,
          sessions: g.sessions.set(into,
            { ...s, rev: s.rev + 1, state: "Completed", completions: s.completions + 1 }),
          fastForwards: g.fastForwards.union(Set({ target: t, source: s.source })) }
        { ...answer(move(done, into, s.source, true), "FastForwarded"),
          into: into, from: s.from, moves: if (into == "main") Set("main") else Set(),
          workflow: "merge", tags: Set("FastForwarded") }
      }
    } else {
      val rel = nextRelational(g)
      val m = reconcile(g, into, t, s.source, id, rel)
      if (not(m.ok)) {
        val crossing = mergeBases(g, t, s.source).size() >= 2
        { ...answer(g, m.why),
          tags: if (crossing and m.why == "BothModified") Set(m.why, "crissCrossBothModified")
            else Set(m.why) }
      } else {
        val c = { ...m.commit, guarded: guardedMain(g, into), permit: permit, epochAt: g.epoch }
        val recorded = record(g, c, true,
          fromWorldParents(at(g, t).selected, at(g, s.source).selected))
        val done = { ...recorded, sessions: recorded.sessions.set(into,
          { ...s, rev: s.rev + 1, state: "Completed", completions: s.completions + 1 }) }
        val T = at(g, t)
        val S = at(g, s.source)
        val tags = Set("Merged")
          .union(if (c.bases.size() >= 2) Set("crissCrossMerged") else Set())
          .union(if (c.derived != T.derived and c.derived != S.derived
                     and scan(c) != scan(T)) Set("causalRecompute") else Set())
        { ...answer(move(done, into, id, MUTANT != "M18b"), "Merged"),
          into: into, from: s.from, moves: if (into == "main") Set("main") else Set(),
          workflow: "merge", tags: tags }
      }
    }
  }

  // A directed patch of `x` against its first parent, applied to branch `b`.
  pure def patch(g: Git, b: str, x: int, id: int, back: bool, path: str): Merge = {
    val X = at(g, x)
    val P = at(g, X.parents[0])
    val from = if (back) X else P
    val dest = if (back) P else X
    val cur = tip(g, b)
    val touched = FIELDS.filter(f => fieldOf(X, f) != fieldOf(P, f))
    val clean = touched.forall(f => fieldOf(cur, f) == fieldOf(from, f))
    val delta = X.events.exclude(P.events)
    val compensation = delta.map(e => { origin: id, key: e.key, weight: 0 - e.weight, of: e.origin })
    val events =
      if (not(back)) cur.events.union(delta)
      else if (MUTANT == "M13") cur.events.exclude(delta)
      else cur.events.union(compensation)
    val base = child(g, b, id)
    val c = derive({ ...touched.fold(base, (acc, f) => setField(acc, f, fieldOf(dest, f))),
      events: events,
      own: if (not(back)) delta else if (MUTANT == "M13") Set() else compensation,
      path: path,
      reverts: if (back) x else NOBODY,
    })
    val why =
      if (back and X.effect == 1) "ExternalEffectCannotRewind"
      else if (not(clean)) "PatchConflict"
      // The patched edge carries an elevation on either side of it.
      else if (b == "main" and (X.elevated == 1 or P.elevated == 1) and MUTANT != "M14b")
        "EmergencyElevationRefused"
      else "Committed"
    { ok: why == "Committed", why: why, commit: c }
  }

  pure def patchAnswer(g: Git, b: str, x: int, back: bool, path: str, undone: Set[int]): Answer = {
    val id = nextId(g)
    val bypass = if (path == "pick") "M7a-cherry-pick" else "M7a-revert"
    if (guardedMain(g, b) and MUTANT != bypass) answer(g, "ProtectedBranch")
    else {
      val p = patch(g, b, x, id, back, path)
      if (not(p.ok)) answer(g, p.why)
      else {
        val c = { ...p.commit, guarded: guardedMain(g, b), selected: nextRelational(g) }
        val recorded = record(g, c, true, [tip(g, b).selected])
        val g2 = { ...move(recorded, b, id, true), undone: g.undone.set(b, undone) }
        { ...answer(g2, path), into: b, moves: if (b == "main") Set("main") else Set(),
          tags: Set(path) }
      }
    }
  }

  pure def revertAnswer(g: Git, b: str, x: int): Answer = {
    val X = at(g, x)
    val undone = if (X.parents.length() == 2) g.undone.get(b).union(Set(X.parents[1]))
      else g.undone.get(b)
    patchAnswer(g, b, x, true, "revert", undone)
  }

  // Reverts the revert of the merge that brought `s`.
  pure def reapplyAnswer(g: Git, b: str, s: int): Answer = {
    val reverts = at(g, g.refs.get(b)).fp.filter(r => {
      val R = at(g, r)
      R.path == "revert" and has(g, R.reverts)
        and at(g, R.reverts).parents.length() == 2 and at(g, R.reverts).parents[1] == s
    })
    val r = reverts.fold(NOBODY, (m, x) => if (x > m) x else m)
    val a = patchAnswer(g, b, r, true, "reapply", g.undone.get(b).exclude(Set(s)))
    { ...a, tags: if (a.reply == "reapply") Set("reapplied") else a.tags }
  }

  pure def pickAnswer(g: Git, b: str, x: int): Answer =
    patchAnswer(g, b, x, false, "pick", g.undone.get(b))

  pure def retireAnswer(g: Git, b: str): Answer =
    if (b == "main" and g.protected and MUTANT != "M7b") answer(g, "DeleteForbidden")
    else answer({ ...g, retired: g.retired.union(Set(b)) }, "Retired")

  pure def createAnswer(g: Git): Answer = {
    val m = g.refs.get("main")
    { ...answer({ ...g,
        refs: g.refs.put("eco", m),
        held: g.held.put("eco", Set(m)),
        undone: g.undone.put("eco", Set()),
        footprint: g.footprint.put("eco", g.footprint.get("main")),
        indexCheckpoint: g.indexCheckpoint.put("eco", g.indexCheckpoint.get("main")) }, "Created"),
      workflow: "fork" }
  }

  pure def protectAnswer(g: Git): Answer =
    answer({ ...g, protected: true, epoch: g.epoch + 1 }, "Protected")

  pure def policyAnswer(g: Git): Answer = answer({ ...g, epoch: g.epoch + 1 }, "PolicyChanged")

  // Forks, pins and leases ----------------------------------------------------

  pure def forkChain(g: Git, f: int): Set[int] =
    if (f == 0) Set(0)
    else {
      val p = g.forks.get(f).parent
      if (p == 0) Set(0, f) else Set(0, f, p).union(if (g.forks.get(p).parent == 0) Set() else Set(g.forks.get(p).parent))
    }

  pure def descendants(g: Git, f: int): Set[int] =
    g.forks.keys().filter(d => d != f and forkChain(g, d).contains(f))

  // Each nonzero fork number also identifies a distinct forker. Admission
  // intersects the actor's live production grant, all origin ceilings, and
  // all forkers' grants as they stand now in production.
  pure def liveCeiling(g: Git, f: int): bool = and {
    tip(g, "main").grant == 1,
    forkChain(g, f).exclude(Set(0)).forall(x =>
      g.forks.get(x).ceiling and g.liveForkers.contains(x)),
  }

  pure def forkAnswer(g: Git, parent: int, sandboxed: bool): Answer = {
    val f = g.forks.keys().size() + 1
    // A mutant grants every fork the full ceiling, whatever its origin holds.
    val forker = g.liveForkers.contains(f)
    val ceiling = MUTANT == "ForkCeilingUnbound" or (forker and liveCeiling(g, parent))
    val fork = { parent: parent, at: g.refs.get("main"), lease: "Active", sandboxed: sandboxed,
      inherited: tip(g, "main").dispatching == 1, ceiling: ceiling,
      grantedAt: tip(g, "main").grant, forkerGrantedAt: forker,
      writeGrant: 0, writeForkers: Set(), discarded: false, delta: 0 }
    answer({ ...g, forks: g.forks.put(f, fork), segments: g.segments.union(Set(f)) }, "Forked")
  }

  // A fork write is judged against the live ceiling. A mutant reads only the
  // ceiling the fork was granted at its origin, missing a later revocation.
  pure def forkWriteAnswer(g: Git, f: int): Answer = {
    val admitted =
      if (MUTANT == "ForkCeilingIgnoresLiveGrant") g.forks.get(f).ceiling else liveCeiling(g, f)
    if (not(admitted)) answer(g, "ForkCeilingExceeded")
    else answer({ ...g, forks: g.forks.set(f, { ...g.forks.get(f), delta: -1,
      writeGrant: tip(g, "main").grant, writeForkers: g.liveForkers }) }, "ForkWritten")
  }

  // Fork maintenance ends an elapsed lease: the fork admits no new reader.
  pure def expireAnswer(g: Git, f: int, nested: bool): Answer =
    { ...answer({ ...g, forks: g.forks.set(f, { ...g.forks.get(f), lease: "Expiring" }) }, "LeaseEnded"),
      tags: if (nested) Set("LeaseEnded", "leaseEndedUnderNestedLoan") else Set("LeaseEnded") }

  // The Store releases an ended fork's pin once no reader of it remains and every
  // fork nested in it is released: its lease is then Expired. A mutant reads only
  // the fork's own readers.
  pure def reclaimable(g: Git, ls: int -> int, f: int): bool = and {
    g.forks.get(f).lease == "Expiring",
    ls.get(f) == 0,
    MUTANT == "M3" or descendants(g, f).forall(d => g.forks.get(d).lease == "Expired"),
  }

  pure def reclaimAnswer(g: Git, f: int): Answer = {
    val nested = descendants(g, f).size() > 0
    { ...answer({ ...g, forks: g.forks.set(f, { ...g.forks.get(f), lease: "Expired" }),
        segments: g.segments.exclude(Set(f)) }, "Released"),
      tags: if (nested) Set("Released", "nestedReleased") else Set("Released") }
  }

  // A discarded fork admits nothing new; a reader it still has keeps it.
  pure def discardAnswer(g: Git, f: int): Answer = {
    val fk = g.forks.get(f)
    answer({ ...g, forks: g.forks.set(f,
      { ...fk, discarded: true, lease: if (fk.lease == "Active") "Expiring" else fk.lease }) },
      "Discarded")
  }

  // `promote_from_fork`: import the fork's authored closure, merge it, and record
  // the PromotionKey fate, in one commit.
  pure def promoted(g: Git, f: int, key: int, replay: bool): Answer = {
    val fk = g.forks.get(f)
    val i = nextId(g)
    val m = i + 1
    val B = at(g, fk.at)
    val shipment = { origin: i, key: 10 + key, weight: fk.delta, of: NOBODY }
    val imported = derive({ ...B,
      parents: [fk.at], anc: B.anc.union(Set(i)), fp: B.fp.union(Set(i)),
      selected: nextRelational(g), events: B.events.union(Set(shipment)), own: Set(shipment),
      effect: 0, path: "import", bases: Set(), guarded: false, permit: NOPERMIT,
      epochAt: g.epoch, reverts: NOBODY, digest: 0 })
    val withImport = record(g, imported, true, [B.selected])
    val skipsImport = MUTANT == "M5"
    val source = if (skipsImport) 0 - f else i
    val base = if (skipsImport) g else withImport
    val T = tip(g, "main")
    val events = T.events.union(Set(shipment))
    val mid = if (skipsImport) i else m
    val c = derive({ ...T,
      parents: [g.refs.get("main"), source],
      anc: T.anc.union(if (skipsImport) Set(mid) else imported.anc.union(Set(mid))),
      fp: T.fp.union(Set(mid)),
      selected: nextRelational(base),
      events: events,
      own: Set(),
      effect: 0, path: "promote", bases: if (skipsImport) Set() else mergeBases(withImport, g.refs.get("main"), i),
      guarded: g.protected, permit: NOPERMIT, epochAt: g.epoch, reverts: NOBODY, digest: 0 })
    val recorded = record(base, c, true,
      [T.selected].concat(if (skipsImport) [] else [imported.selected]))
    val settled = { ...move(recorded, "main", mid, true),
      fates: if (MUTANT == "M11") g.fates else g.fates.put(key, mid),
      imports: g.imports.put(key, f),
      settlements: g.settlements.put(key,
        if (g.settlements.keys().contains(key)) g.settlements.get(key) + 1 else 1) }
    { ...answer(settled, "Promoted"), into: "main", moves: Set("main"),
      tags: if (replay) Set("Promoted", "promotionReplayed") else Set("Promoted") }
  }

  pure def promoteAnswer(g: Git, f: int, key: int): Answer =
    if (g.fates.keys().contains(key)) answer(g, "AlreadySettled")
    else promoted(g, f, key, false)

  // `recover_promotion`: answer from the recorded fate, never by promoting again.
  pure def recoverAnswer(g: Git, key: int): Answer =
    if (g.fates.keys().contains(key)) {
      val f = g.imports.get(key)
      { ...answer(g, "AlreadySettled"),
        tags: if (g.forks.get(f).discarded and g.settlements.get(key) == 1)
          Set("AlreadySettled", "recoveredOnce") else Set("AlreadySettled") }
    }
    // A mutant that records no fate replays the retained import.
    else if (g.imports.keys().contains(key)) promoted(g, g.imports.get(key), key, true)
    else answer(g, "PromotionUnknown")

  // Personal workspace ProductRef ------------------------------------------

  pure def wsHead(g: Git): int = g.ws[g.wsAt]

  pure def wsEditAnswer(g: Git, value: int, effect: int): Answer = {
    val id = nextId(g)
    val h = at(g, wsHead(g))
    val c = derive({ ...h, parents: [wsHead(g)], anc: h.anc.union(Set(id)), fp: h.fp.union(Set(id)),
      a: value, own: Set(), effect: effect, path: "personal", bases: Set(), guarded: false,
      permit: NOPERMIT, epochAt: g.epoch, reverts: NOBODY, digest: 0, selected: h.selected })
    val ws = g.ws.slice(0, g.wsAt + 1).append(id)
    { ...answer({ ...record(g, c, false, []), ws: ws, wsAt: g.wsAt + 1,
        wsPins: if (MUTANT == "WorkspaceOrphanPin") g.wsPins else Map(),
        wsRevision: g.wsRevision + 1 }, "Committed"), moves: Set("ws") }
  }

  pure val WS_PIN: Store::PinId = 1

  pure def navigateAnswer(g: Git, expected: int, backward: bool, acrossReopen: bool): Answer = {
    val target = if (backward) g.wsAt - 1 else g.wsAt + 1
    if (expected != g.wsRevision) answer(g, "HeadMoved")
    else if (g.wsProtected) answer(g, "SharedBranchRequiresRevert")
    else if (backward and target < 0) answer(g, "AtRoot")
    else if (not(backward) and target >= g.ws.length()) answer(g, "AtTip")
    else if (backward and at(g, wsHead(g)).effect == 1)
      answer(g, "ExternalEffectCannotRewind")
    else {
      val tip = g.ws[g.ws.length() - 1]
      val pins = if (target == g.ws.length() - 1) Map() else Map(WS_PIN -> tip)
      val reply = if (backward) "Undone" else "Redone"
      { ...answer({ ...g, wsAt: target, wsRevision: g.wsRevision + 1, wsPins: pins }, reply),
        moves: Set("ws"),
        tags: if (backward) Set("undo") else if (acrossReopen) Set("redoAcrossReopen") else Set("redo") }
    }
  }

  // Portable review archive -------------------------------------------------

  pure def importAnswer(g: Git, p: Packet): Answer = {
    val verified = p.digest == digestOf(p.target, p.source, p.epoch) and p.epoch == g.epoch
    val t = g.refs.get("main")
    if (not(verified) and MUTANT != "M19a") answer(g, "ArchiveRejected")
    else if (not(p.sharedFrontier)) answer(g, "ReviewArchiveFrontierMissing")
    else if (t != p.target) answer(g, "Moved")
    else if (custodyRefusal(at(g, t), at(g, p.source)) != "")
      answer(g, custodyRefusal(at(g, t), at(g, p.source)))
    else if (at(g, t).anc.contains(p.source)) answer(g, "AlreadyCurrent")
    else {
      val id = nextId(g)
      val m = reconcile(g, "main", t, p.source, id, nextRelational(g))
      if (not(m.ok)) answer(g, m.why)
      else {
        val c = { ...m.commit, path: "archive", guarded: g.protected,
          permit: { epoch: p.epoch, target: p.target, source: p.source },
          epochAt: g.epoch, digest: p.digest }
        val recorded = record(g, c, true, fromWorldParents(at(g, t).selected, at(g, p.source).selected))
        { ...answer(move(recorded, "main", id, true), "Imported"), into: "main", moves: Set("main") }
      }
    }
  }

  // Composition -------------------------------------------------------------

  pure val ROOT: Commit = {
    parents: [], anc: Set(0), fp: Set(0), selected: 0,
    a: 0, b: 0, h: 0, counter: 0, events: Set(), own: Set(), derived: 0, arm: 0,
    owner: 1, child: 0, nameLive: 1, nameValue: 0, grant: 1, elevated: 0, program: 1,
    dispatching: 0, effect: 0, path: "root", bases: Set(), guarded: false,
    permit: NOPERMIT, epochAt: 0, reverts: NOBODY, digest: 0,
  }

  pure val GENESIS: Git = {
    commits: Map(0 -> ROOT),
    receipts: Map(0 -> []),
    fastForwards: Set(),
    refs: Map("main" -> 0),
    held: Map("main" -> Set(0)),
    undone: Map("main" -> Set()),
    retired: Set(),
    protected: false,
    epoch: 0,
    sessions: Map(),
    fates: Map(),
    imports: Map(),
    settlements: Map(),
    forks: Map(),
    liveForkers: FORKS,
    segments: Set(0),
    dryRun: "V1",
    ws: [0],
    wsAt: 0,
    wsPins: Map(),
    wsProtected: false,
    mainRevision: 0,
    wsRevision: 0,
    indexCheckpoint: Map("main" -> { live: 1, value: 0 }),
    footprint: Map("main" -> 0),
    times: [],
    audit: 0,
    answered: 0,
    lineage: 1,
  }

  action workflowUnchanged = all {
    Workflow::durable' = Workflow::durable, Workflow::heads' = Workflow::heads,
    Workflow::cut' = Workflow::cut, Workflow::base' = Workflow::base,
    Workflow::clock' = Workflow::clock, Workflow::prepared' = Workflow::prepared,
    Workflow::ledger' = Workflow::ledger, Workflow::last' = Workflow::last,
  }

  action volatileUnchanged = all {
    outcome' = outcome, seen' = seen, loans' = loans, nameIndex' = nameIndex,
    staging' = staging, bundle' = bundle, provider' = provider, reached' = reached,
  }

  action othersUnchanged = all {
    Store::unchanged, MainRef::unchanged, WorkspaceRef::unchanged, workflowUnchanged,
    Naming::unchanged,
  }

  action init = all {
    Store::init, MainRef::init, WorkspaceRef::init, Workflow::init, Naming::init,
    git' = GENESIS,
    staged' = [],
    outcome' = "none",
    seen' = Map(),
    loans' = Map(1 -> 0, 2 -> 0),
    nameIndex' = Map("main" -> { live: 1, value: 0 }),
    staging' = false,
    bundle' = NOPACKET,
    provider' = Set(),
    reached' = Set(),
  }

  // Whether the Home can take a request: open, and no commit in flight.
  val ready: bool = and { Store::Idle, staged == [] }

  // The lineage events a change of main's name publishes: its end, its return on a
  // fresh generation, or an amendment re-minted on one.
  pure def lineageOf(before: Commit, after: Commit, gen: int): List[Naming::Event] =
    if (before.nameLive == 1 and after.nameLive == 0) [Naming::retire("n")]
    else if (before.nameLive == 0 and after.nameLive == 1)
      [{ ...Naming::restore("n", gen), value: after.nameValue }]
    else if (after.nameLive == 1 and before.nameValue != after.nameValue and MUTANT != "OmitsPreserve")
      [{ ...Naming::preserve("n", gen), value: after.nameValue }]
    else []

  // BeginCommit: the request's effect is staged under the commit lease. A ProductRef
  // it moves forks the head it expects, a merge between main and eco prepares
  // WorkflowMerge on what the participant holds, and the naming lineage of main's
  // name rides in the same commit.
  action begin(answered: Answer): bool = {
    val evs = lineageOf(tip(git, "main"), tip(answered.git, "main"), Naming::nextGen)
    val ans = { ...answered, git: { ...answered.git, lineage: answered.git.lineage + evs.length() } }
    all {
    ready,
    nextId(ans.git) <= MAX_COMMITS,
    Store::BeginCommit,
    // A mutant appends the lineage to the log before the Store commit is durable.
    if (MUTANT == "SplitsNamingLineage") Naming::Commit(evs) else Naming::Stage(evs),
    // A mutant makes the ProductRef durable before the Store commit is.
    if (ans.moves.contains("main")) (if (MUTANT == "SplitsPublication") MainRef::Advance else MainRef::Fork)
    else MainRef::unchanged,
    if (ans.moves.contains("ws")) WorkspaceRef::Fork else WorkspaceRef::unchanged,
    if (ans.workflow == "merge") Workflow::PrepareMerge(ans.into, ans.from) else workflowUnchanged,
    staged' = [ans],
    git' = git,
    }
  }

  def workflowClean(ans: Answer): bool =
    ans.workflow != "merge" or and {
      Workflow::cut,
      Workflow::prepared == [],
      Workflow::clock < Workflow::MAXIMUM_REVISION,
      Workflow::clean(Workflow::heads.get(ans.into), Workflow::heads.get(ans.from), Workflow::base),
    }

  // A merge between main and eco that WorkflowMerge does not decide clean is
  // refused, and publishes nothing but its audit event.
  def gate(g: Git, ans: Answer): Answer =
    if (workflowClean(ans)) ans else answer(g, "WorkflowConflict")

  action request(g: Git, ans: Answer): bool = all { begin(gate(g, ans)), volatileUnchanged }

  // The WAL barrier. A staged ProductRef gesture stages its head.
  action Flush: bool = all {
    Store::FlushJournal,
    if (MainRef::fork != MainRef::NONE and not(MainRef::Integrating)) MainRef::StageIntegrate
    else MainRef::unchanged,
    if (WorkspaceRef::fork != WorkspaceRef::NONE and not(WorkspaceRef::Integrating))
      WorkspaceRef::StageIntegrate
    else WorkspaceRef::unchanged,
    workflowUnchanged, Naming::unchanged,
    git' = git, staged' = staged,
    volatileUnchanged,
  }

  // Every owner's effect of the staged commit, as the seal or recovery applies it.
  action apply(ans: Answer, wall: int, reply: str): bool = {
    val last = if (git.times.length() == 0) 0 else git.times[git.times.length() - 1]
    all {
      git' = { ...ans.git, times: ans.git.times.append(if (wall > last) wall else last) },
      staged' = [],
      if (MainRef::Integrating) MainRef::FlushIntegrate else MainRef::unchanged,
      if (WorkspaceRef::Integrating) WorkspaceRef::FlushIntegrate else WorkspaceRef::unchanged,
      Naming::Publish,
      if (ans.workflow == "merge") Workflow::PublishMerge
      else if (ans.workflow == "fork") Workflow::Fork
      else workflowUnchanged,
      outcome' = reply,
      nameIndex' = folds(ans.git),
      reached' = reached.union(ans.tags),
      seen' = seen, loans' = loans, staging' = staging, bundle' = bundle, provider' = provider,
    }
  }

  // SealManifest: the commit is published and its reply delivered.
  action Seal(wall: int): bool = all {
    staged.length() > 0,
    Store::SealWithPins(staged[0].git.wsPins),
    apply(staged[0], wall, staged[0].reply),
  }

  action Crash: bool = all {
    Store::CrashKill,
    MainRef::unchanged, WorkspaceRef::unchanged, workflowUnchanged, Naming::unchanged,
    git' = git, staged' = staged,
    outcome' = "Crashed",
    reached' = reached.union(
      if (staged.length() > 0 and staged[0].reply == "Promoted") Set("promotionReplyLost")
      else Set()),
    seen' = seen, loans' = loans, nameIndex' = nameIndex, staging' = staging,
    bundle' = bundle, provider' = provider,
  }

  action BeginRecover: bool = all {
    Store::BeginRecover,
    MainRef::unchanged, WorkspaceRef::unchanged, workflowUnchanged, Naming::unchanged,
    git' = git, staged' = staged, volatileUnchanged,
  }

  // Recovery resolves the in-flight commit, and every owner with it. A commit
  // recovery applies is one whose reply nobody received.
  action Resolve(resolved: int, wall: int): bool = {
    val applies = staged.length() > 0 and Store::pendingWrite == "journal_flushed_pre_manifest"
      and resolved == Store::pendingTarget
    all {
      Store::RecoverWithPins(resolved, if (applies) staged[0].git.wsPins else git.wsPins),
      if (applies) apply(staged[0], wall, "ReplyLost")
      else all {
        git' = git, staged' = [],
        MainRef::unchanged, WorkspaceRef::unchanged, workflowUnchanged, volatileUnchanged,
        Naming::Drop,
      },
    }
  }

  // Reopen drops everything volatile, restarts both ProductRefs and WorkflowMerge,
  // and rebuilds the derived naming index from the lineage the Store holds. A
  // sandbox's posture is checked before any adapter attaches.
  action Reopen: bool = {
    val sandboxDispatch = git.forks.keys().exists(f =>
      git.forks.get(f).sandboxed and git.forks.get(f).inherited and not(git.forks.get(f).discarded))
    all {
      Store::FinishRecover,
      MainRef::Restart, WorkspaceRef::Restart, Workflow::CrashAndReopen, Naming::Reopen,
      git' = git, staged' = staged,
      outcome' = "Reopened",
      seen' = Map(),
      loans' = loans.keys().mapBy(_ => 0),
      nameIndex' = if (MUTANT == "M12b") git.indexCheckpoint else replayNames(git, Naming::events),
      staging' = false,
      bundle' = bundle,
      provider' = provider.union(if (MUTANT == "M4" and sandboxDispatch) Set("sandbox") else Set()),
      reached' = reached.union(if (reached.contains("undo")) Set("reopenAfterUndo") else Set()),
    }
  }

  // Requests ----------------------------------------------------------------

  action Edit(b: str, change: str, value: int): bool = all {
    live(git, b), admissible(git, b, change),
    request(git, editAnswer(git, b, change, value)),
  }

  action CreateBranch: bool = all {
    not(git.refs.keys().contains("eco")),
    request(git, createAnswer(git)),
  }

  action Protect: bool = all { not(git.protected), live(git, "main"), request(git, protectAnswer(git)) }
  action ChangePolicy: bool = all { git.protected, request(git, policyAnswer(git)) }

  action Propose(who: str, into: str, from: str): bool = all {
    into != from, live(git, into), live(git, from),
    ready,
    val ans = proposeAnswer(git, into, from)
    all {
      begin(ans),
      seen' = seen.put(who, { into: into, rev: ans.git.sessions.get(into).rev, state: "Open" }),
      outcome' = outcome, loans' = loans, nameIndex' = nameIndex, staging' = staging,
      bundle' = bundle, provider' = provider, reached' = reached,
    },
  }

  // A second resumer reads the session as it stands.
  action Resume(who: str, into: str): bool = all {
    ready,
    git.sessions.keys().contains(into),
    val s = session(git, into)
    seen' = seen.put(who, { into: into, rev: s.rev, state: s.state }),
    git' = git, staged' = staged, othersUnchanged,
    outcome' = outcome, loans' = loans, nameIndex' = nameIndex, staging' = staging,
    bundle' = bundle, provider' = provider, reached' = reached,
  }

  // A resumer's step, taken on the session it read. A stale read is refused.
  action Step(who: str, into: str, act: str): bool = all {
    ready,
    seen.keys().contains(who),
    live(git, into),
    val s = seen.get(who)
    val fresh = current(git, who, into, s)
    val ans = gate(git,
      if (not(fresh)) answer(git, "StaleSession")
      else if (act == "approve") approveAnswer(git, into)
      else if (act == "cancel") cancelAnswer(git, into)
      else publishAnswer(git, into))
    val state = if (act == "approve") "Approved" else if (act == "cancel") "Cancelled" else "Completed"
    val advances = Set("Approved", "Cancelled", "Merged", "FastForwarded").contains(ans.reply)
    all {
      s.into == into,
      s.state == "Open" or s.state == "Approved",
      begin(ans),
      seen' = if (advances) seen.set(who, { into: into, rev: session(git, into).rev + 1, state: state })
        else seen,
      outcome' = outcome, loans' = loans, nameIndex' = nameIndex, staging' = staging,
      bundle' = bundle, provider' = provider, reached' = reached,
    },
  }

  action Revert(b: str, x: int): bool = all {
    live(git, b), has(git, x), x != 0, tip(git, b).fp.contains(x),
    at(git, x).path != "revert" and at(git, x).path != "reapply",
    at(git, x).parents.indices().forall(i => has(git, at(git, x).parents[i])),
    request(git, revertAnswer(git, b, x)),
  }

  action Reapply(b: str, s: int): bool = all {
    live(git, b), git.undone.get(b).contains(s),
    tip(git, b).fp.exists(r => at(git, r).path == "revert" and has(git, at(git, r).reverts)
      and at(git, at(git, r).reverts).parents.length() == 2
      and at(git, at(git, r).reverts).parents[1] == s),
    request(git, reapplyAnswer(git, b, s)),
  }

  action CherryPick(b: str, x: int): bool = all {
    live(git, b), has(git, x), x != 0, not(tip(git, b).anc.contains(x)),
    at(git, x).parents.length() == 1,
    request(git, pickAnswer(git, b, x)),
  }

  action Retire(b: str): bool = all {
    live(git, b),
    request(git, retireAnswer(git, b)),
  }

  action ForkEnvironment(parent: int, sandboxed: bool): bool = all {
    git.forks.keys().size() < FORKS.size(),
    parent == 0 or (git.forks.keys().contains(parent) and git.forks.get(parent).lease == "Active"),
    request(git, forkAnswer(git, parent, sandboxed)),
  }

  action RevokeForker(f: int): bool = all {
    git.liveForkers.contains(f),
    request(git, answer({ ...git, liveForkers: git.liveForkers.exclude(Set(f)) }, "ForkerRevoked")),
  }

  action ForkWrite(f: int): bool = all {
    git.forks.keys().contains(f),
    git.forks.get(f).lease == "Active", git.forks.get(f).delta == 0,
    request(git, forkWriteAnswer(git, f)),
  }

  action OpenLoan(f: int): bool = all {
    ready,
    git.forks.keys().contains(f), git.forks.get(f).lease == "Active",
    loans' = loans.set(f, loans.get(f) + 1),
    git' = git, staged' = staged, othersUnchanged,
    outcome' = outcome, seen' = seen, nameIndex' = nameIndex, staging' = staging,
    bundle' = bundle, provider' = provider,
    // A read through every segment the fork's chain holds.
    reached' = reached,
  }

  action CloseLoan(f: int): bool = all {
    ready,
    loans.keys().contains(f), loans.get(f) > 0,
    loans' = loans.set(f, loans.get(f) - 1),
    git' = git, staged' = staged, othersUnchanged,
    outcome' = outcome, seen' = seen, nameIndex' = nameIndex, staging' = staging,
    bundle' = bundle, provider' = provider, reached' = reached,
  }

  action ExpireForkLease(f: int): bool = all {
    git.forks.keys().contains(f), git.forks.get(f).lease == "Active",
    request(git, expireAnswer(git, f, descendants(git, f).exists(d => loans.get(d) > 0))),
  }

  action Reclaim(f: int): bool = all {
    git.forks.keys().contains(f), reclaimable(git, loans, f),
    request(git, reclaimAnswer(git, f)),
  }

  action DiscardFork(f: int): bool = all {
    git.forks.keys().contains(f), not(git.forks.get(f).discarded),
    request(git, discardAnswer(git, f)),
  }

  action Promote(f: int, key: int): bool = all {
    git.forks.keys().contains(f), not(git.forks.get(f).discarded),
    git.forks.get(f).delta != 0,
    request(git, promoteAnswer(git, f, key)),
  }

  action RecoverPromotion(key: int): bool = request(git, recoverAnswer(git, key))

  action BeginDryRun: bool = all {
    not(staging), git.dryRun == "V1",
    ready,
    val ans = answer({ ...git, dryRun: if (MUTANT == "M10") "Partial" else git.dryRun }, "DryRunStaged")
    all {
      begin(ans),
      staging' = true,
      outcome' = outcome, seen' = seen, loans' = loans, nameIndex' = nameIndex,
      bundle' = bundle, provider' = provider, reached' = reached,
    },
  }

  action AdmitDryRun: bool = all {
    staging,
    ready,
    begin(answer({ ...git, dryRun: "V2" }, "DryRunAdmitted")),
    staging' = false,
    outcome' = outcome, seen' = seen, loans' = loans, nameIndex' = nameIndex,
    bundle' = bundle, provider' = provider, reached' = reached,
  }

  action WorkspaceEdit(value: int): bool = request(git, wsEditAnswer(git, value, 0))
  action WorkspaceEffect(value: int): bool = request(git, wsEditAnswer(git, value, 1))
  action ProtectWorkspace: bool =
    request(git, answer({ ...git, wsProtected: true,
      ws: git.ws.slice(0, git.wsAt + 1), wsPins: Map() }, "Protected"))

  action NavigateWorkspaceUndo(expected: int, backward: bool): bool =
    request(git, navigateAnswer(git, expected, backward, reached.contains("reopenAfterUndo")))

  action UndoStep: bool = all { git.wsAt > 0, NavigateWorkspaceUndo(git.wsRevision, true) }
  action RedoTo(rev: int): bool = all {
    rev == git.wsAt + 1, rev < git.ws.length(),
    NavigateWorkspaceUndo(git.wsRevision, false),
  }

  action CheckpointIndex: bool = request(git, answer({ ...git, indexCheckpoint: nameIndex }, "IndexCheckpointed"))

  action ExportArchive: bool = all {
    ready, live(git, "eco"),
    val t = git.refs.get("main")
    val s = git.refs.get("eco")
    bundle' = { sharedFrontier: true, made: true, target: t, source: s, epoch: git.epoch, digest: digestOf(t, s, git.epoch) },
    git' = git, staged' = staged, othersUnchanged,
    outcome' = outcome, seen' = seen, loans' = loans, nameIndex' = nameIndex, staging' = staging,
    provider' = provider, reached' = reached,
  }

  // Receive a valid packet from an unrelated Home. Its commit identifiers
  // have no meaning in the receiving Home, even if their ordinals coincide.
  action ReceiveForeignArchive: bool = all {
    ready,
    bundle' = { sharedFrontier: false, made: true, target: 0, source: 0,
      epoch: git.epoch, digest: digestOf(0, 0, git.epoch) },
    git' = git, staged' = staged, othersUnchanged,
    outcome' = outcome, seen' = seen, loans' = loans, nameIndex' = nameIndex, staging' = staging,
    provider' = provider, reached' = reached,
  }

  // A packet altered in transit: its source no longer matches its digest.
  action TamperArchive(source: int): bool = all {
    ready, bundle.made, has(git, source), source != bundle.source,
    bundle' = { ...bundle, source: source },
    git' = git, staged' = staged, othersUnchanged,
    outcome' = outcome, seen' = seen, loans' = loans, nameIndex' = nameIndex, staging' = staging,
    provider' = provider, reached' = reached,
  }

  action ImportArchive: bool = all { bundle.made, request(git, importAnswer(git, bundle)) }

  // Production dispatches what its outbox holds.
  action Dispatch: bool = all {
    live(git, "main"), tip(git, "main").dispatching == 1, not(guardedMain(git, "main")),
    begin(editAnswer(git, "main", "settle", 0)),
    provider' = provider.union(Set("main")),
    outcome' = outcome, seen' = seen, loans' = loans, nameIndex' = nameIndex, staging' = staging,
    bundle' = bundle, reached' = reached,
  }

  // The derived naming index is lost on disk, as an outside fault.
  action DestroyIndex: bool = all {
    ready,
    git' = { ...git, indexCheckpoint: git.refs.keys().mapBy(_ => LOST) },
    staged' = staged, othersUnchanged, volatileUnchanged,
  }

  // A step of WorkflowMerge that is no shared action.
  action WorkflowStep: bool = all {
    ready,
    Workflow::prepared == [],
    git' = git, staged' = staged, Store::unchanged, MainRef::unchanged, WorkspaceRef::unchanged,
    Naming::unchanged, volatileUnchanged,
    any {
      { nondet b = oneOf(Workflow::BRANCHES) Workflow::Enroll(b, "d1") },
      { nondet b = oneOf(Workflow::BRANCHES) nondet id = oneOf(1.to(Workflow::MAXIMUM_REVISION))
        Workflow::ApproveWithEvidence(b, id) },
      { nondet b = oneOf(Workflow::BRANCHES) nondet id = oneOf(1.to(Workflow::MAXIMUM_REVISION))
        Workflow::Perform(b, id) },
      { nondet b = oneOf(Workflow::BRANCHES) nondet v = oneOf(Workflow::VALUES)
        Workflow::EditDependedField(b, v) },
    },
  }

  pure val CHANGES = Set("a", "b", "h", "ship", "split", "amend", "delete", "child", "revoke",
    "elevate", "upgrade", "stage", "other")

  action step = any {
    { nondet b = oneOf(SHARED) nondet c = oneOf(CHANGES) nondet v = oneOf(Set(1, 2))
      Edit(b, c, v) },
    CreateBranch,
    Protect,
    ChangePolicy,
    { nondet who = oneOf(RESUMERS) nondet into = oneOf(SHARED) nondet from = oneOf(SHARED)
      Propose(who, into, from) },
    { nondet who = oneOf(RESUMERS) nondet into = oneOf(SHARED) Resume(who, into) },
    { nondet who = oneOf(RESUMERS) nondet into = oneOf(SHARED)
      nondet act = oneOf(Set("approve", "cancel", "publish")) Step(who, into, act) },
    { nondet b = oneOf(SHARED) nondet x = oneOf(git.commits.keys()) Revert(b, x) },
    { nondet b = oneOf(SHARED) nondet s = oneOf(git.commits.keys()) Reapply(b, s) },
    { nondet b = oneOf(SHARED) nondet x = oneOf(git.commits.keys()) CherryPick(b, x) },
    { nondet coin = oneOf(1.to(8)) nondet b = oneOf(SHARED) all { coin == 1, Retire(b) } },
    { nondet p = oneOf(Set(0, 1)) nondet s = oneOf(Set(true, false)) ForkEnvironment(p, s) },
    { nondet f = oneOf(FORKS) ForkWrite(f) },
    { nondet f = oneOf(FORKS) RevokeForker(f) },
    { nondet f = oneOf(FORKS) OpenLoan(f) },
    { nondet f = oneOf(FORKS) CloseLoan(f) },
    { nondet f = oneOf(FORKS) ExpireForkLease(f) },
    { nondet f = oneOf(FORKS) Reclaim(f) },
    { nondet f = oneOf(FORKS) DiscardFork(f) },
    { nondet f = oneOf(FORKS) nondet k = oneOf(KEYS) Promote(f, k) },
    { nondet k = oneOf(KEYS) RecoverPromotion(k) },
    BeginDryRun,
    AdmitDryRun,
    { nondet v = oneOf(Set(1, 2)) WorkspaceEdit(v) },
    UndoStep,
    WorkspaceEffect(1),
    ProtectWorkspace,
    NavigateWorkspaceUndo(git.wsRevision - 1, true),
    { nondet rev = oneOf(1.to(3)) RedoTo(rev) },
    CheckpointIndex,
    ExportArchive,
    { nondet s = oneOf(git.commits.keys()) TamperArchive(s) },
    ImportArchive,
    Dispatch,
    { nondet coin = oneOf(1.to(4)) all { coin == 1, DestroyIndex } },
    WorkflowStep,
    Flush,
    { nondet w = oneOf(Set(0, 1, 2)) Seal(w) },
    { nondet coin = oneOf(1.to(6)) all { coin == 1, Crash } },
    BeginRecover,
    { nondet r = oneOf(Store::Resolutions) nondet w = oneOf(Set(0, 1, 2)) Resolve(r, w) },
    Reopen,
  }

  // Exercise workspace requests against every Store durability barrier.
  action workspaceStep = any {
    { nondet v = oneOf(1.to(4)) WorkspaceEdit(v) },
    WorkspaceEffect(1),
    ProtectWorkspace,
    { nondet offset = oneOf(Set(0, 1)) nondet backward = oneOf(Set(true, false))
      NavigateWorkspaceUndo(git.wsRevision - offset, backward) },
    Flush,
    Seal(0),
    Crash,
    BeginRecover,
    { nondet r = oneOf(Store::Resolutions) Resolve(r, 0) },
    Reopen,
  }

  // A Home that only edits, cuts eco and merges. `quint run --step=mergeStep`
  // reaches the merge witnesses (criss-cross merges and conflicts, causal
  // recomputation, the shared projection, the cross-program, revocation and
  // elevation refusals) that `step`'s other requests dilute to almost nothing.
  action mergeStep = any {
    { nondet b = oneOf(SHARED)
      nondet c = oneOf(Set("a", "b", "h", "revoke", "elevate", "upgrade", "other"))
      nondet v = oneOf(Set(1, 2))
      Edit(b, c, v) },
    CreateBranch,
    // Two resumers, so two merges can cross.
    { nondet who = oneOf(RESUMERS) nondet into = oneOf(SHARED) nondet from = oneOf(SHARED)
      Propose(who, into, from) },
    { nondet who = oneOf(RESUMERS) nondet into = oneOf(SHARED) Step(who, into, "publish") },
    Flush,
    Seal(0),
  }

  // Scripted Homes ----------------------------------------------------------
  //
  // Each runs a Home through one hard state. SemanticGitSound expects the sound
  // answers and the witness; each mutant of SemanticGitMutants.qnt expects the
  // invariant it loses. A sound Home checks every invariant after every barrier.

  action ResolveApplied: bool = Resolve(Store::pendingTarget, 0)
  action ResolveDropped: bool = Resolve(Store::durableHead, 0)
  val checked: bool = MUTANT != "none" or inv

  run req(request: bool): bool = request.then(Flush).expect(checked).then(Seal(0)).expect(checked)
  run reopen: bool =
    Crash.then(BeginRecover).then(ResolveDropped).then(Reopen).expect(checked)
  run merge(who: str, into: str, from: str): bool =
    req(Propose(who, into, from)).then(req(Step(who, into, "publish")))
  run eco: bool = init.then(req(CreateBranch))

  // Two merges cross: main takes eco while eco takes main.
  run crissCross: bool = eco
    .then(req(Edit("main", "a", 1))).then(req(Edit("eco", "b", 1)))
    .then(req(Propose("r1", "main", "eco"))).then(req(Propose("r2", "eco", "main")))
    .then(req(Step("r1", "main", "publish"))).then(req(Step("r2", "eco", "publish")))
  run crissCrossMerge: bool = crissCross.then(req(Edit("main", "h", 1))).then(merge("r1", "main", "eco"))
  run crissCrossConflict: bool = crissCross.then(req(Edit("eco", "a", 2))).then(merge("r1", "main", "eco"))

  run nestedFork: bool = init
    .then(req(ForkEnvironment(0, true))).then(req(ForkEnvironment(1, true))).then(OpenLoan(2))
    .then(req(ExpireForkLease(1)))
  run nestedLease: bool = nestedFork
    .then(req(DiscardFork(2))).then(CloseLoan(2)).then(req(Reclaim(2))).then(req(Reclaim(1)))
  // Releases the ended parent while its child still reads through it.
  run reclaimUnderLoan: bool = nestedFork.then(req(Reclaim(1)))

  run promotion: bool = init.then(req(ForkEnvironment(0, false))).then(req(ForkWrite(1)))
  run promotionLost: bool = promotion
    .then(Promote(1, 1)).then(Flush).then(Crash).then(BeginRecover).then(ResolveApplied).then(Reopen)
    .then(req(DiscardFork(1))).then(req(RecoverPromotion(1)))
  run promotionDiscarded: bool = promotion.then(req(Promote(1, 1))).then(req(DiscardFork(1)))

  run races: bool = eco
    .then(req(Edit("eco", "a", 1))).then(req(Propose("r1", "main", "eco")))
    .then(req(Edit("main", "b", 1))).then(req(Step("r1", "main", "publish")))
    .then(req(Propose("r1", "main", "eco"))).then(Resume("r2", "main"))
    .then(req(Step("r1", "main", "cancel"))).then(req(Step("r2", "main", "approve")))
  run approvedAfterCancel: bool = races.then(req(Step("r2", "main", "publish")))

  // eco's a lands on main as commit 3, a revert undoes it as 4, and a second merge
  // of the same source meets the undone merge.
  run mergedThenReverted: bool = eco
    .then(req(Edit("eco", "a", 1))).then(req(Edit("main", "b", 1)))
    .then(merge("r1", "main", "eco")).then(req(Revert("main", 3)))
    .then(merge("r1", "main", "eco"))
  run undoneMerge: bool = mergedThenReverted.then(req(Reapply("main", 1)))

  run threeWorkspaceWrites: bool = init.then(req(WorkspaceEdit(1)))
    .then(req(WorkspaceEdit(2))).then(req(WorkspaceEdit(3)))

  run rewoundWorkspace: bool = threeWorkspaceWrites.then(req(NavigateWorkspaceUndo(3, true)))
  run personalRedo: bool = rewoundWorkspace.then(reopen).then(req(NavigateWorkspaceUndo(4, false)))
  run divergedWorkspace = rewoundWorkspace.then(req(WorkspaceEdit(4)))

  run elevation: bool = eco
    .then(req(Edit("eco", "elevate", 0))).then(req(Edit("main", "h", 1)))
    .then(merge("r1", "main", "eco"))
  // eco elevates and reverts it; main has not moved, so publishing eco would be a
  // fast-forward whose range still holds the elevation.
  run elevationReverted: bool = eco
    .then(req(Edit("eco", "elevate", 0))).then(req(Revert("eco", 1)))
  run elevationRevertedThenFastForwarded: bool = elevationReverted.then(merge("r1", "main", "eco"))
  // The same range merged after main moves.
  run elevationRevertedThenMerged: bool = elevationReverted
    .then(req(Edit("main", "h", 1))).then(merge("r1", "main", "eco"))
  run grantRevoked: bool = eco
    .then(req(Edit("eco", "b", 1))).then(req(Edit("main", "revoke", 0)))
    .then(merge("r1", "main", "eco"))
  run rebac: bool = elevation
    .then(req(Edit("eco", "b", 1))).then(req(Edit("main", "revoke", 0)))
    .then(merge("r1", "main", "eco"))

  run causal: bool = eco
    .then(req(Edit("main", "a", 1))).then(req(Edit("eco", "b", 1))).then(merge("r1", "main", "eco"))
  // eco turns the conditional arm off while main edits elsewhere.
  run armSwitched: bool = init.then(req(Edit("main", "a", 1))).then(req(CreateBranch))
    .then(req(Edit("eco", "a", 2))).then(req(Edit("main", "b", 1))).then(merge("r1", "main", "eco"))
  run crossProgram: bool = eco
    .then(req(Edit("eco", "upgrade", 0))).then(req(Edit("main", "a", 1))).then(merge("r1", "main", "eco"))
  run unsettledDispatch: bool = eco
    .then(req(Edit("eco", "a", 1))).then(req(Edit("main", "stage", 0))).then(merge("r1", "eco", "main"))
  run crossProgramFastForward: bool = eco
    .then(req(Edit("eco", "upgrade", 0))).then(merge("r1", "main", "eco"))
  run unsettledDispatchFastForward: bool = eco
    .then(req(Edit("main", "stage", 0))).then(merge("r1", "eco", "main"))
  run sharedProjection: bool = eco
    .then(req(Edit("main", "other", 0))).then(req(Edit("eco", "other", 0))).then(merge("r1", "main", "eco"))

  run shipments(onMain: int, onEco: int): bool = eco
    .then(req(Edit("main", "ship", onMain))).then(req(Edit("eco", "ship", onEco)))
    .then(merge("r1", "main", "eco"))
  run splitAndAmend: bool = eco
    .then(req(Edit("main", "split", 0))).then(req(Edit("eco", "amend", 0))).then(merge("r1", "main", "eco"))
  run modifyDelete: bool = eco
    .then(req(Edit("main", "delete", 0))).then(req(Edit("eco", "child", 0))).then(merge("r1", "main", "eco"))
  // The derived naming index is checkpointed, falls behind, and is lost.
  run indexLoss: bool = init.then(req(CheckpointIndex)).then(req(Edit("main", "amend", 0)))
    .then(DestroyIndex).then(reopen)
  run sandboxReopen: bool =
    init.then(req(Edit("main", "stage", 0))).then(req(ForkEnvironment(0, true))).then(reopen)
  run dryRunCrash: bool = init.then(req(BeginDryRun)).then(reopen)
  run revertShipment: bool = init.then(req(Edit("main", "ship", 1))).then(req(Revert("main", 1)))
  // M = merge(main, eco), then eco takes M: eco is only M's second parent.
  run secondParentOnly: bool = eco
    .then(req(Edit("eco", "a", 1))).then(req(Edit("main", "b", 1)))
    .then(merge("r1", "main", "eco")).then(merge("r1", "eco", "main"))

  run protectedMain: bool = init.then(req(Edit("main", "a", 1))).then(req(CreateBranch))
    .then(req(Edit("eco", "b", 1))).then(req(Edit("main", "child", 0))).then(req(Protect))
  run directWrite: bool = protectedMain.then(req(Edit("main", "h", 1)))
  run protectedPick: bool = protectedMain.then(req(CherryPick("main", 2)))
  run protectedRevert: bool = protectedMain.then(req(Revert("main", 1)))
  run protectedRetire: bool = protectedMain.then(req(Retire("main")))
  run approved: bool = protectedMain.then(req(Propose("r1", "main", "eco")))
    .then(req(Step("r1", "main", "approve")))
  run reviewedMerge: bool = approved.then(req(Step("r1", "main", "publish")))
  run epochDrift: bool = approved.then(req(ChangePolicy)).then(req(Step("r1", "main", "publish")))
  run staleDigest: bool = approved.then(req(Edit("eco", "h", 1)))
    .then(req(Propose("r1", "main", "eco"))).then(req(Step("r1", "main", "publish")))

  run hiddenEdit(f: str): bool = eco.then(req(Edit("eco", f, 1)))
  // A hidden edit beside a shown one.
  run hiddenBesideShown: bool = hiddenEdit("h").then(req(Edit("eco", "a", 1)))

  // The production grant is revoked after a fork was granted under it, and before
  // one is forked.
  run forkThenRevoked: bool = init.then(req(ForkEnvironment(0, false)))
    .then(req(Edit("main", "revoke", 0))).then(req(ForkWrite(1)))
  run revokedThenForked: bool = init.then(req(Edit("main", "revoke", 0)))
    .then(req(ForkEnvironment(0, false))).then(req(ForkEnvironment(1, false)))
  run revokedThenForkWritten: bool = revokedThenForked.then(req(ForkWrite(2)))
  run ancestorForkerRevoked: bool = init.then(req(ForkEnvironment(0, false)))
    .then(req(ForkEnvironment(1, false))).then(req(RevokeForker(1))).then(req(ForkWrite(2)))
  run tamperedArchive: bool = eco
    .then(req(Edit("eco", "a", 1))).then(req(Edit("eco", "h", 1))).then(req(Edit("main", "b", 1)))
    .then(ExportArchive).then(TamperArchive(1)).then(req(ImportArchive))
  run archive: bool = eco
    .then(req(Edit("eco", "a", 1))).then(req(Edit("main", "b", 1)))
    .then(ExportArchive).then(req(ImportArchive))
  // A merge whose ProductRef gesture a crash cuts before the seal.
  run cutMerge: bool = init.then(Edit("main", "a", 1)).then(Flush).then(Crash).then(BeginRecover)
    .then(ResolveDropped).then(Reopen)
  // A split of main's name a crash cuts at the WAL barrier, and one recovery applies.
  run cutSplit: bool = init.then(Edit("main", "split", 0)).then(Flush).then(Crash).then(BeginRecover)
    .then(ResolveDropped).then(Reopen)
  run recoveredSplit: bool = init.then(Edit("main", "split", 0)).then(Flush).then(Crash)
    .then(BeginRecover).then(ResolveApplied).then(Reopen)
  // A merge that brings eco's amendment of the name onto main re-mints it.
  run amendedAndMerged: bool = eco.then(req(Edit("eco", "amend", 0))).then(req(Edit("main", "a", 1)))
    .then(merge("r1", "main", "eco"))

  // Invariants --------------------------------------------------------------
  //
  // Each is numbered as in milestones/semantic-git.md §9.1. They read the sealed
  // root, which is what a reader after any crash sees.

  val commitIds: Set[int] = git.commits.keys()
  val merges: Set[int] = commitIds.filter(c => at(git, c).path == "merge" or at(git, c).path == "archive")

  // Ancestry recomputed from parent edges alone, independent of the kernel's.
  def ancestry(c: int): Set[int] =
    1.to(MAX_COMMITS).fold(Set(c), (s, _) => s.union(s.map(x => parentSet(git, x)).flatten()))

  // Legacy SemanticGit.tla: TypeOK, WorldParentsValid, ReceiptParentsValid,
  // NoDanglingParent and ProjectionFaithful.
  val TypeOK: bool = and {
    commitIds == 0.to(commitIds.size() - 1),
    git.receipts.keys() == 0.to(git.receipts.keys().size() - 1),
    commitIds.forall(c => git.receipts.keys().contains(at(git, c).selected)),
  }

  pure def distinct(ps: List[int]): bool =
    ps.length() <= 2 and ps.indices().forall(i => ps.indices().forall(j => i != j implies ps[i] != ps[j]))

  val WorldParentsValid: bool = commitIds.forall(c => distinct(at(git, c).parents))
  val ReceiptParentsValid: bool = git.receipts.keys().forall(r => distinct(git.receipts.get(r)))

  // Inv 12 (with legacy NoDanglingParent): every parent is an earlier commit held
  // locally. A parent only a live fork holds is dangling once the fork goes.
  val NoDanglingParent: bool = and {
    commitIds.forall(c => at(git, c).parents.indices().forall(i => {
      val p = at(git, c).parents[i]
      if (has(git, p)) p < c
      else p < 0 and git.forks.keys().contains(0 - p) and not(git.forks.get(0 - p).discarded)
    })),
    git.receipts.keys().forall(r => git.receipts.get(r).indices().forall(i => git.receipts.get(r)[i] < r)),
  }

  val ProjectionFaithful: bool = commitIds.forall(c => {
    val parents = at(git, c).parents
    val recorded = git.receipts.get(at(git, c).selected)
    val fresh = commitIds.forall(e => e < c implies at(git, e).selected != at(git, c).selected)
    val local = parents.indices().forall(i => has(git, parents[i]))
    (parents.length() > 0 and fresh and local) implies and {
      recorded.length() > 0,
      recorded[0] == at(git, parents[0]).selected,
      recorded.indices().map(i => recorded[i]) == parents.indices().map(i => at(git, parents[i]).selected),
    }
  })

  // Inv 1: a merge was reconciled at exactly the maximal common ancestors.
  val MergeBaseExact: bool = merges.forall(c => {
    val ps = at(git, c).parents
    val common = ancestry(ps[0]).intersect(ancestry(ps[1]))
    at(git, c).bases == common.filter(x => not(common.exists(y => y != x and ancestry(y).contains(x))))
  })

  pure def basesAgree(g: Git, f: str, bases: Set[int]): bool = baseValues(g, f, bases).size() == 1

  // Inv 2: where the bases disagree on a field, a merge auto-resolves it only
  // when both sides already hold one value.
  val AllBasesAgree: bool = merges.forall(c => {
    val C = at(git, c)
    val T = at(git, C.parents[0])
    val S = at(git, C.parents[1])
    FIELDS.forall(f => not(basesAgree(git, f, C.bases))
      implies (fieldOf(T, f) == fieldOf(S, f) and fieldOf(C, f) == fieldOf(T, f)))
  })

  // Inv 3: a counter is the sum of the events every ancestor introduced.
  val CounterDeltaConservation: bool = commitIds.forall(c => {
    val C = at(git, c)
    and {
      C.counter == sum(C.events),
      C.events == C.anc.filter(x => has(git, x)).map(x => at(git, x).own).flatten(),
    }
  })

  // Inv 4 and 5: a field one side changed takes that side's value, and a field
  // both changed apart never merges silently.
  val OneSidedChangePreserved: bool = merges.forall(c => {
    val C = at(git, c)
    val T = at(git, C.parents[0])
    val S = at(git, C.parents[1])
    FIELDS.forall(f => basesAgree(git, f, C.bases) implies {
      val bv = fieldOf(at(git, minimum(C.bases)), f)
      and {
        fieldOf(T, f) == bv implies fieldOf(C, f) == fieldOf(S, f),
        fieldOf(S, f) == bv implies fieldOf(C, f) == fieldOf(T, f),
      }
    })
  })

  val NoSilentResolution: bool = merges.forall(c => {
    val C = at(git, c)
    val T = at(git, C.parents[0])
    val S = at(git, C.parents[1])
    FIELDS.forall(f => basesAgree(git, f, C.bases) implies {
      val bv = fieldOf(at(git, minimum(C.bases)), f)
      not(fieldOf(T, f) != bv and fieldOf(S, f) != bv and fieldOf(T, f) != fieldOf(S, f))
    })
  })

  // Inv 6: field reconciliation does not depend on which side is the target.
  val ConditionalSymmetry: bool = live(git, "eco") implies {
    val t = git.refs.get("main")
    val s = git.refs.get("eco")
    val read = consulted(mergeBases(git, t, s))
    FIELDS.forall(f => {
      val one = fieldMerge(fieldOf(at(git, t), f), fieldOf(at(git, s), f), baseValues(git, f, read))
      val other = fieldMerge(fieldOf(at(git, s), f), fieldOf(at(git, t), f), baseValues(git, f, read))
      one.ok == other.ok and (one.ok implies one.v == other.v)
    })
  }

  // Inv 7: a merge a revert undid is never answered AlreadyCurrent.
  val SourceAlreadyMergedIsNoop: bool = not(reached.contains("AlreadyCurrentAfterUndo"))

  // Inv 8: a revert restores what its target changed and keeps both events.
  val CherryPickAndRevertSoundness: bool = commitIds.forall(r => {
    val R = at(git, r)
    (R.path == "revert" and R.parents[0] == R.reverts) implies {
      val X = at(git, R.reverts)
      val P = at(git, X.parents[0])
      and {
        R.a == P.a, R.b == P.b, R.h == P.h,
        R.counter == P.counter,
        X.events.subseteq(R.events),
      }
    }
  })

  // Inv 9: a sandbox never dispatches outbound.
  val SandboxNoOutboundBleed: bool = not(provider.contains("sandbox"))

  // Inv 10: every segment a live fork or an open reader loan reaches is allocated.
  val StoreGCPinSafety: bool = git.forks.keys().forall(f =>
    (loans.get(f) > 0 or git.forks.get(f).lease != "Expired") implies forkChain(git, f).subseteq(git.segments))

  // Inv 11: frontier effective times never go back, so resolution at a time is a
  // prefix of the index.
  val AsOfPrefixClosed: bool =
    git.times.indices().forall(i => git.times.indices().forall(j => i < j implies git.times[i] <= git.times[j]))

  // Inv 12: a dry run is V1 or fully admitted V2 at every barrier but its own staging.
  val DryRunAtomic: bool = not(staging) implies Set("V1", "V2").contains(git.dryRun)

  // Inv 13: a protected branch moves only by a reviewed merge whose permit names
  // the current epoch and the heads it publishes, and is never retired.
  val ProtectionAtCAS: bool = and {
    commitIds.forall(c => {
      val C = at(git, c)
      C.guarded implies and {
        Set("merge", "promote", "archive").contains(C.path),
        C.path == "merge" implies and {
          C.permit.epoch == C.epochAt,
          C.permit.target == C.parents[0],
          C.permit.source == C.parents[1],
        },
      }
    }),
    not(git.protected and git.retired.contains("main")),
  }

  // Inv 14: a session completes at most once and never once cancelled; a
  // PromotionKey settles at most once; ProductRevision only grows.
  val SessionDurableCompletesOnce: bool = and {
    git.sessions.keys().forall(b => {
      val s = git.sessions.get(b)
      s.completions <= 1 and not(s.cancelled and s.completions > 0)
    }),
    git.settlements.keys().forall(k => git.settlements.get(k) <= 1),
  }

  // Inv 15: what the restricted principal sees of a merge does not depend on what
  // it may not see. `a` is visible; `b` is a denied ReBAC subject; `h` lies outside
  // the predeclared scope.
  //
  // `scopedAnswer` is what the Home answers `preview_merge_within`: it reads the
  // whole Home, raw ancestry and hidden fields included. `disclosed` is what the
  // answer may depend on, computed from the visible projection alone: the visible
  // values of both tips and of the bases. Two worlds alike in that projection, one
  // whose source tip equals the target's (AlreadyCurrent) and one whose source
  // made only hidden edits, must answer alike, so the Home's answer must equal the
  // one `disclosed` gives (S16).
  type Visible = { t: int, s: int, bases: Set[int] }

  pure def visibleOf(g: Git, t: int, s: int): Visible =
    { t: at(g, t).a, s: at(g, s).a, bases: mergeBases(g, t, s).map(x => at(g, x).a) }

  // Nothing visible to bring is AlreadyCurrent; otherwise the visible rows.
  pure def disclosed(v: Visible): Set[str] =
    if (v.bases == Set(v.s)) Set("AlreadyCurrent")
    else Set("Preview").union(if (v.t != v.s) Set("a") else Set())

  pure def scopedAnswer(g: Git, t: int, s: int): Set[str] = {
    val T = at(g, t)
    val S = at(g, s)
    val bases = mergeBases(g, t, s)
    val hiddenScope = changedSince(g, T, "h", bases) or changedSince(g, S, "h", bases)
    val hiddenSubject = changedSince(g, T, "b", bases) or changedSince(g, S, "b", bases)
    // Whether the source brings anything the caller is shown. A mutant answers
    // from the raw tips, so a source with only hidden edits is not current.
    val current =
      if (MUTANT == "CurrentByRawTips") T.anc.contains(s)
      else T.anc.contains(s) or not(changedSince(g, S, "a", bases))
    Set(if (current) "AlreadyCurrent"
        else if (MUTANT == "M6b" and hiddenScope) "DisclosureInsufficient" else "Preview")
      .union(if (not(current) and T.a != S.a) Set("a") else Set())
      .union(if (MUTANT == "M6a" and hiddenScope) Set("Withheld") else Set())
      .union(if (MUTANT == "M14a" and hiddenSubject) Set("b") else Set())
  }

  val DiffNonInterference: bool = SHARED.forall(into => SHARED.forall(from =>
    (live(git, into) and live(git, from)) implies {
      val t = git.refs.get(into)
      val s = git.refs.get(from)
      scopedAnswer(git, t, s) == disclosed(visibleOf(git, t, s))
    }))

  // What a principal may do in a fork is never more than its origin granted, the
  // live Home grants now, and its parent fork may do: a fork's ceiling is granted
  // only under the live production grant and its parent's ceiling, and no write is
  // admitted beyond the ceiling as it stands when the write is made.
  val ForkGrantCeiling: bool = git.forks.keys().forall(f => {
    val fk = git.forks.get(f)
    and {
      fk.ceiling implies (fk.grantedAt == 1 and fk.forkerGrantedAt
        and (fk.parent == 0 or git.forks.get(fk.parent).ceiling)),
      fk.delta != 0 implies (fk.ceiling and fk.writeGrant == 1
        and forkChain(git, f).exclude(Set(0)).subseteq(fk.writeForkers)),
    }
  })

  // Inv 16: a shared branch's history only grows along its first parents; the
  // personal ProductRef's redo tree holds its head; the naming index is the fold
  // of the lineage the Store holds; no revert rewinds an external effect.
  val ParentOrderCanonical: bool = SHARED.forall(b =>
    live(git, b) implies git.held.get(b).subseteq(tip(git, b).fp))

  val workspacePinCount: int = Store::redoPins.keys().size()

  val RedoTipPinSafety: bool =
    Store::redoPins == (if (git.wsAt + 1 < git.ws.length())
      Map(WS_PIN -> git.ws[git.ws.length() - 1]) else Map())

  val WorkspaceRefPreserved: bool = and {
    RedoTipPinSafety,
    git.wsAt >= 0, git.wsAt < git.ws.length(),
    git.ws.indices().forall(i => has(git, git.ws[i])),
  }

  // A merge never joins a split of the name with an amendment of it: Naming 7B's
  // precedence answers NamingConflict.
  val LineageReplayExact: bool = and {
    not(Store::crashed) implies nameIndex == folds(git),
    merges.forall(c => {
      val C = at(git, c)
      val T = at(git, C.parents[0])
      val S = at(git, C.parents[1])
      val splitT = T.nameLive == 0 and changedSince(git, T, "nameLive", C.bases)
      val splitS = S.nameLive == 0 and changedSince(git, S, "nameLive", C.bases)
      not((splitT and changedSince(git, S, "nameValue", C.bases))
        or (splitS and changedSince(git, T, "nameValue", C.bases)))
    }),
  }

  val ExternalEffectCannotRewind: bool = and {
    commitIds.forall(r =>
      at(git, r).path == "revert" implies at(git, at(git, r).reverts).effect == 0),
    git.ws.indices().forall(i => i > git.wsAt implies at(git, git.ws[i]).effect == 0),
  }

  // Inv 17: an emergency elevation never reaches main: no commit of main's
  // history holds one, its first-parent chain or any range a merge brought in.
  // And no merge carries an edit made under a grant the target revoked.
  val EmergencyElevationNeverPersists: bool =
    tip(git, "main").anc.forall(c => has(git, c) implies at(git, c).elevated == 0)

  val ConcurrentGrantRevocationConflicts: bool = merges.forall(c => {
    val C = at(git, c)
    val T = at(git, C.parents[0])
    val S = at(git, C.parents[1])
    not(T.grant == 0 and changedSince(git, T, "grant", C.bases) and changedSince(git, S, "b", C.bases))
  })

  // Inv 18: a derived output and a conditional arm equal a fresh evaluation.
  val MergedDerivedEqualsFreshEval: bool = commitIds.forall(c => {
    val C = at(git, c)
    C.derived == C.a + C.b and C.arm == (if (C.a == 1) 1 else 0)
  })

  // Inv 20: no merge crosses program versions or carries an unsettled dispatch.
  val ProgramEpochAndCustodySoundness: bool = {
    val published = git.fastForwards.union(merges.map(c => {
      val ps = at(git, c).parents
      { target: ps[0], source: ps[1] }
    }))
    published.forall(p => {
      val T = at(git, p.target)
      val S = at(git, p.source)
      T.program == S.program and T.dispatching == 0 and S.dispatching == 0
    })
  }

  // Inv 21: no structural child outlives its parent; every maintained footprint
  // matches a full scan.
  val StructuralGraphAndFootprintExactness: bool = and {
    commitIds.forall(c => at(git, c).owner == 0 implies at(git, c).child == -1),
    SHARED.forall(b => live(git, b) implies git.footprint.get(b) == scan(tip(git, b))),
  }

  // Inv 22: an admitted archive carried its own digest and the current epoch, and
  // every answer emitted its audit event.
  val PortableArchiveAndAuditCompleteness: bool = and {
    commitIds.forall(c => at(git, c).path == "archive" implies {
      val C = at(git, c)
      C.digest == digestOf(C.permit.target, C.permit.source, C.permit.epoch)
        and C.permit.epoch == C.epochAt
    }),
    git.audit == git.answered,
  }

  // What PersistentNaming holds of main's name: its log length and its holder.
  val namingLog: int = Naming::events.length()
  val nameHolder: Naming::Holder = Naming::live.get("n")

  // The naming lineage the Store's root records is the log PersistentNaming holds:
  // as many events, ending in main's name live exactly when main's tip holds it.
  val NamingLineageAtomic: bool = and {
    Naming::events.length() == git.lineage,
    Naming::live.get("n").alive == (tip(git, "main").nameLive == 1),
  }

  // Composition: every owner's effect of a commit reached its Store commit, so
  // after any crash the owners agree. ProductRevision counts every movement.
  val PublicationAtomic: bool = (not(Store::crashed) and staged == []) implies and {
    MainRef::durable == git.mainRevision,
    MainRef::live == MainRef::durable,
    WorkspaceRef::durable == git.wsRevision,
    Store::durableHead == git.answered,
    Workflow::cut == git.refs.keys().contains("eco"),
    NamingLineageAtomic,
  }

  val owners: bool = and {
    Store::inv, MainRef::inv, WorkspaceRef::inv, Workflow::inv, Naming::inv,
  }

  val inv: bool = and {
    TypeOK, WorldParentsValid, ReceiptParentsValid, NoDanglingParent, ProjectionFaithful,
    MergeBaseExact, AllBasesAgree, CounterDeltaConservation, OneSidedChangePreserved,
    NoSilentResolution, ConditionalSymmetry, SourceAlreadyMergedIsNoop,
    CherryPickAndRevertSoundness, SandboxNoOutboundBleed, StoreGCPinSafety, AsOfPrefixClosed,
    DryRunAtomic, ProtectionAtCAS, SessionDurableCompletesOnce, DiffNonInterference,
    ForkGrantCeiling, ParentOrderCanonical, WorkspaceRefPreserved, LineageReplayExact,
    ExternalEffectCannotRewind, EmergencyElevationNeverPersists,
    ConcurrentGrantRevocationConflicts, MergedDerivedEqualsFreshEval,
    ProgramEpochAndCustodySoundness, StructuralGraphAndFootprintExactness,
    PortableArchiveAndAuditCompleteness, PublicationAtomic, owners,
  }

  // Non-vacuity witnesses (§9.4). Each is reachable: SemanticGitWitnesses runs a
  // Home into it, and `quint run --witnesses` counts the random runs that reach it.

  // 1. A criss-cross: a merge at two or more maximal bases, both where every base
  // agrees and where the sides changed one field apart.
  val CrissCrossMerged: bool = reached.contains("crissCrossMerged")
  val CrissCrossConflicted: bool = reached.contains("crissCrossBothModified")
  // 2. A parent fork's lease ends while its nested child holds a reader loan, and
  // the chain is released once the loan closes.
  val NestedLeaseSurvived: bool =
    reached.contains("leaseEndedUnderNestedLoan") and reached.contains("nestedReleased")
  // 3. A promotion whose reply a crash lost, recovered once after its fork is gone.
  val PromotionRecoveredOnce: bool =
    reached.contains("promotionReplyLost") and reached.contains("recoveredOnce")
  // 4. A target moved under a session, and a resumer's stale revision refused.
  val CasRacesRefused: bool = reached.contains("Moved") and reached.contains("StaleSession")
  // 5. A reverted merge refused as PreviouslyUndoneMerge and explicitly reapplied,
  // and a personal undo redone across a reopen.
  val UndoneMergeReapplied: bool =
    reached.contains("PreviouslyUndoneMerge") and reached.contains("reapplied")
  val PersonalRedoAcrossReopen: bool = reached.contains("redoAcrossReopen")
  // 6. A merge refused for a concurrent grant revocation, and one for an emergency
  // elevation.
  val RebacMergeRefused: bool =
    reached.contains("RebacGrantStale") and reached.contains("EmergencyElevationRefused")
  // 7. Disjoint authored edits whose merge recomputes a derived output and moves the
  // maintained footprint.
  val CausalRecomputed: bool = reached.contains("causalRecompute")
  // 8. A merge refused across program versions.
  val CrossProgramRefused: bool = reached.contains("ProgramVersionMismatch")
  // A fork write refused once the live grant no longer reaches it.
  val ForkCeilingContracted: bool = reached.contains("ForkCeilingExceeded")
  // SemanticGitWitnessSharedProjection.tla: two World parents select one Relational
  // commit, and the merge records it once.
  val SharedProjection: bool = merges.exists(c => {
    val ps = at(git, c).parents
    has(git, ps[1]) and at(git, ps[0]).selected == at(git, ps[1]).selected
  })
}

module SemanticGitSound {
  import SemanticGit(MUTANT = "none", MAX_COMMITS = 8).* from "./SemanticGit"

  // The non-vacuity witnesses of §9.4, every invariant checked at every barrier.
  run crissCrossMergedTest = crissCrossMerge.expect(and {
    CrissCrossMerged, outcome == "Merged", tip(git, "main").bases.size() == 2 })
  run crissCrossConflictedTest = crissCrossConflict.expect(and {
    CrissCrossConflicted, outcome == "BothModified" })
  run nestedLeaseSurvivedTest = nestedLease.expect(and {
    NestedLeaseSurvived, git.segments == Set(0) })
  run promotionRecoveredOnceTest = promotionLost.expect(and {
    PromotionRecoveredOnce, outcome == "AlreadySettled", git.settlements.get(1) == 1 })
  run casRacesRefusedTest = races.expect(and { CasRacesRefused, outcome == "StaleSession" })
  run undoneMergeReappliedTest = undoneMerge.expect(and {
    UndoneMergeReapplied, outcome == "reapply", tip(git, "main").a == 1 })
  run workspaceDivergenceTest = divergedWorkspace
    .expect(and { git.wsPins == Map(), at(git, wsHead(git)).a == 4 })
  run workspaceStaleCasTest = rewoundWorkspace.then(req(NavigateWorkspaceUndo(3, true)))
    .expect(and { outcome == "HeadMoved", git.wsRevision == 4, git.wsPins.keys() == Set(WS_PIN) })
  run workspaceEffectTest = init.then(req(WorkspaceEffect(1))).then(req(NavigateWorkspaceUndo(1, true)))
    .expect(and { outcome == "ExternalEffectCannotRewind", git.wsRevision == 1 })
  run workspaceProtectedTest = threeWorkspaceWrites.then(req(ProtectWorkspace))
    .then(req(NavigateWorkspaceUndo(3, true)))
    .expect(and { outcome == "SharedBranchRequiresRevert", git.wsRevision == 3 })

  run inheritedForkTargetAcrossReopenTest = crissCross.then(reopen).expect({
    val forkPoint = git.refs.get("main")
    val parents = at(git, forkPoint).parents
    and {
      forkInherits(git, forkPoint, forkPoint),
      forkInherits(git, forkPoint, parents[0]),
      forkInherits(git, forkPoint, 0),
      not(forkInherits(git, forkPoint, parents[1])),
    }
  })

  run personalRedoAcrossReopenTest = personalRedo.expect(and {
    PersonalRedoAcrossReopen, git.wsAt == 3, git.wsRevision == 5, git.wsPins == Map() })
  run rebacMergeRefusedTest = rebac.expect(and { RebacMergeRefused, outcome == "RebacGrantStale" })
  run causalRecomputedTest = causal.expect(and {
    CausalRecomputed, tip(git, "main").derived == 2, git.footprint.get("main") == 2 })
  run crossProgramRefusedTest = crossProgram.expect(and {
    CrossProgramRefused, outcome == "ProgramVersionMismatch" })
  run crossProgramFastForwardRefusedTest = crossProgramFastForward.expect(and {
    outcome == "ProgramVersionMismatch", git.refs.get("main") == 0, inv })
  run unsettledDispatchFastForwardRefusedTest = unsettledDispatchFastForward.expect(and {
    outcome == "ExternalDispatchUnsettled", git.refs.get("eco") == 0, inv })
  run sharedProjectionTest = sharedProjection.expect(SharedProjection)

  // What the sound Home answers where each mutant goes wrong.
  run independentShipmentsCountTwiceTest = shipments(1, 1).expect(tip(git, "main").counter == -2)
  run distinctShipmentsSumTest = shipments(1, 2).expect(tip(git, "main").counter == -2)
  run staleResumerCannotPublishTest = approvedAfterCancel.expect(and {
    outcome == "StaleSession", session(git, "main").completions == 0 })
  run reclaimUnderLoanRefusedTest = nestedFork.then(Reclaim(1)).fail()
  run sandboxNeverDispatchesTest = sandboxReopen.expect(provider == Set())
  run promotionImportsBeforeSettlingTest = promotionDiscarded.expect(and {
    outcome == "Discarded", tip(git, "main").parents[1] == 1 })
  run hiddenEditsLeaveTranscriptTest = hiddenEdit("h").then(req(Edit("eco", "b", 1))).expect(DiffNonInterference)
  // S16(b): eco holds only hidden edits, so the caller is answered as if its tip
  // were main's, and the owner is not.
  run hiddenOnlyEditIsAlreadyCurrentTest = hiddenEdit("h").expect(and {
    scopedAnswer(git, git.refs.get("main"), git.refs.get("eco")) == Set("AlreadyCurrent"),
    not(tip(git, "main").anc.contains(git.refs.get("eco"))),
    DiffNonInterference })
  run hiddenBesideShownPreviewsTest = hiddenBesideShown.expect(and {
    scopedAnswer(git, git.refs.get("main"), git.refs.get("eco")) == Set("Preview", "a"),
    DiffNonInterference })
  run forkWriteBeyondRevokedGrantRefusedTest = forkThenRevoked.expect(and {
    ForkCeilingContracted, outcome == "ForkCeilingExceeded", git.forks.get(1).delta == 0,
    git.forks.get(1).ceiling })
  run forkUnderRevokedGrantHasNoCeilingTest = revokedThenForkWritten.expect(and {
    outcome == "ForkCeilingExceeded", not(git.forks.get(1).ceiling),
    not(git.forks.get(2).ceiling), git.forks.get(2).delta == 0 })
  run descendantWriteAfterAncestorForkerRevocationRefusedTest = ancestorForkerRevoked.expect(and {
    outcome == "ForkCeilingExceeded", git.forks.get(2).ceiling, tip(git, "main").grant == 1,
    git.liveForkers.contains(2), ForkGrantCeiling })
  run forkWriteWithinCeilingTest = promotion.expect(and {
    outcome == "ForkWritten", git.forks.get(1).delta == -1 })
  run directWriteRefusedTest = directWrite.expect(outcome == "DirectWriteForbidden")
  run protectedPickRefusedTest = protectedPick.expect(outcome == "ProtectedBranch")
  run protectedRevertRefusedTest = protectedRevert.expect(outcome == "ProtectedBranch")
  run protectedRetireRefusedTest = protectedRetire.expect(outcome == "DeleteForbidden")
  run reviewedMergeLandsTest = reviewedMerge.expect(outcome == "Merged")
  run epochDriftRefusedTest = epochDrift.expect(outcome == "ReviewRequired")
  run staleDigestRefusedTest = staleDigest.expect(outcome == "ReviewRequired")
  run secondParentMergesTest = secondParentOnly.expect(and {
    outcome == "Merged", tip(git, "eco").parents.length() == 2 })
  run dryRunCrashKeepsV1Test = dryRunCrash.expect(git.dryRun == "V1")
  run splitAndAmendConflictTest = splitAndAmend.expect(outcome == "NamingConflict")
  run indexLossRebuildsTest = indexLoss.expect(nameIndex.get("main") == { live: 1, value: 1 })
  run revertCompensatesTest = revertShipment.expect(and {
    tip(git, "main").counter == 0, tip(git, "main").events.size() == 2 })
  run grantRevokedConflictTest = grantRevoked.expect(outcome == "RebacGrantStale")
  run elevationRefusedTest = elevation.expect(outcome == "EmergencyElevationRefused")
  run elevationRevertedThenFastForwardedTest = elevationRevertedThenFastForwarded.expect(and {
    outcome == "EmergencyElevationRefused", git.refs.get("main") == 0, tip(git, "eco").elevated == 0 })
  run elevationRevertedThenMergedTest = elevationRevertedThenMerged.expect(and {
    outcome == "EmergencyElevationRefused", tip(git, "main").parents.length() == 1 })
  run armSwitchedOffTest = armSwitched.expect(and { outcome == "Merged", tip(git, "main").arm == 0 })
  run unsettledDispatchRefusedTest = unsettledDispatch.expect(outcome == "ExternalDispatchUnsettled")
  run modifyDeleteConflictTest = modifyDelete.expect(outcome == "ModifyDelete")
  run tamperedArchiveRejectedTest = tamperedArchive.expect(outcome == "ArchiveRejected")
  run archiveImportsTest = archive.expect(outcome == "Imported")
  run undoneMergeRefusedTest = mergedThenReverted.expect(outcome == "PreviouslyUndoneMerge")
  run approveAfterCancelRefusedTest = races.expect(session(git, "main").state == "Cancelled")
  run cutMergeLeavesOwnersAgreedTest = cutMerge.expect(and {
    PublicationAtomic, git.mainRevision == 0, tip(git, "main").a == 0 })
  run cutSplitLeavesLineageAgreedTest = cutSplit.expect(and {
    PublicationAtomic, namingLog == 1, nameHolder.alive })
  run recoveredSplitPublishesLineageTest = recoveredSplit.expect(and {
    PublicationAtomic, outcome == "Reopened", namingLog == 2,
    not(nameHolder.alive), tip(git, "main").nameLive == 0 })
  run mergedAmendmentRemintsNameTest = amendedAndMerged.expect(and {
    outcome == "Merged", PublicationAtomic, namingLog == 2,
    nameHolder.gen == 2, tip(git, "main").nameValue == 1 })
}

// One settlement on an already admitted target/source pair. The commit list
// counts World publications relative to the original target head. Cutover
// resumes against the same World occurrence.
module AtomicDerivedSettlement {
  const SPLIT: bool
  type Row = { width: int, depth: int }
  type Commit = { authored: Row, derived: int }
  var commits: List[Commit]
  var candidate: Row
  var phase: str

  action init = all {
    commits' = [],
    candidate' = { width: 4, depth: 3 },
    phase' = "retryable",
  }

  action prepare(width: int, depth: int): bool = all {
    phase == "retryable",
    phase' = "prepared",
    candidate' = { width: width, depth: depth },
    commits' = commits,
  }

  action refuse = all {
    phase == "prepared",
    phase' = "retryable",
    candidate' = candidate,
    commits' = commits,
  }

  action publish = all {
    phase == "prepared",
    phase' = "pending",
    candidate' = candidate,
    commits' = commits.append({
      authored: candidate,
      derived: if (SPLIT) 0 else candidate.width * candidate.depth,
    }),
  }

  action cutover = all {
    phase == "pending" or phase == "installed" or phase == "released" or phase == "woken",
    phase' = if (phase == "pending") "installed" else phase,
    candidate' = candidate,
    commits' = commits,
  }

  action release = all {
    phase == "installed",
    phase' = "released",
    candidate' = candidate,
    commits' = commits,
  }

  action wake = all {
    phase == "released",
    phase' = "woken",
    candidate' = candidate,
    commits' = commits,
  }

  action reopen = all {
    phase == "woken",
    phase' = phase,
    candidate' = candidate,
    commits' = commits,
  }

  action step = any {
    {
      nondet width = oneOf(1.to(4))
      nondet depth = oneOf(1.to(7))
      prepare(width, depth)
    },
    refuse, publish, cutover, release, wake, reopen,
  }

  val settlementAtomic = and {
    if (phase == "prepared" or phase == "retryable") commits == [] else commits.length() == 1,
    commits.indices().forall(i => {
      val commit = commits[i]
      commit.authored == candidate and
        commit.derived == commit.authored.width * commit.authored.depth
    }),
  }

  action refusedThenRetried = init.then(prepare(4, 7)).then(refuse)
    .expect(and { settlementAtomic, commits == [] })
    .then(prepare(4, 7))

  action published = refusedThenRetried.then(publish)
}

module AtomicDerivedSettlementSound {
  import AtomicDerivedSettlement(SPLIT = false).*

  run interruptedCutoverTest = published
    .expect(and { settlementAtomic, phase == "pending" })
    .then(cutover).then(cutover)
    .expect(and { settlementAtomic, phase == "installed" })
    .then(release).then(wake).then(reopen)
    .expect(and { settlementAtomic, phase == "woken", commits[0].derived == 28 })

  run prematureWakeRefusedTest = published.then(cutover).then(wake).fail()
}
