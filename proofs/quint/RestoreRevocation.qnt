// Assumptions & Code-Path Map
// System guarantee: a child restored at an earlier point never quietly
// returns access the archive shows was withdrawn after it (Safe). Undecided,
// it is published only where nothing was lost. Acknowledged, it may return
// losses only while the archive still ends where the operator read it.
// Applied, it opens no more than both the point and the archive's end open,
// and a step-up spent by then is never accepted again. One person, one
// group, two abilities and two grant rows on each of a scope, MAIN and one
// fork. A commit may rewrite any of them together.
//
// Assumptions, each after the mutants that drop it:
// - MissesSpends: a step-up spent later is counted and spent in the child.
// - MissesJoins, ForgetsRules: a membership begun later may carry a denial,
//   of its group or of a schema rule.
//   `change` in crates/worth-home/src/later_revocations/memberships.rs
// - MissesBranches: grants on MAIN and on a fork the point holds count.
//   `reachable` in crates/worth-home/src/later_revocations.rs
// - TakesLaterAllow, TakesLaterDenial, LiftsDenial: a rewritten allow is
//   narrowed, a rewritten denial widened, and a lifted one kept.
//   `grant_change` in crates/worth-home/src/later_revocations.rs
// - ReadsUnclamped: a fork's shared allow is compared as its ceiling
//   leaves it.
//   `effective` in crates/worth-relational/src/rows/grants.rs
// - PublishesPart: a withdrawal no row over the point can make stops Apply.
// - AcknowledgesCounts: the acknowledged report is the one found, down to
//   the last position compared.
//   `admit` in crates/worth-home/src/restore.rs
// Environment: the archive's chain is verified, and it holds every commit
// through its end. What the home does after the archive ends is unknown to
// a restore, so a later home step here drops the child it would outdate.
//
// Modeled Rust paths:
// - crates/worth-home/src/restore.rs: restore, admit;
// - crates/worth-home/src/later_revocations.rs: after, reachable,
//   grant_change;
// - crates/worth-home/src/later_revocations/memberships.rs: change;
// - crates/worth-authz/src/facts/grant_bounds.rs: allowed_by_both,
//   denied_by_either;
// - crates/worth-relational/src/rows/grants.rs: fork_grants, narrow,
//   effective;
// - crates/worth-relational/src/commit/fresh_auth.rs: spend_fresh_auth.
// crates/worth-home/tests/suite/later_revocations/restored_access.rs
// records restore_revocation.itf.json from real homes, archives and
// children; RestoreRevocationTrace replays it.
//
// Unmodeled Rust paths: delegated allows (always withdrawn when they
// change), windows, purposes and rank ceilings, nested groups, conflict
// rules (which withhold as the denying rule does) and entity grants. The
// home tests compare those over random worlds. Relations and fields the
// rules read are data, restored as the point holds them, and so are a
// branch deleted later and the protection of a branch, which limits writes.
// A branch's denial also withholds the same ability from its rows; the
// abilities here are data ones on the scope and lifecycle ones on branches.
// A child publishes nothing, so it has no steps of its own.
//
// Rust witnesses:
//   crates/worth-home/tests/suite/later_revocations/restored_access.rs::a_child_opens_what_the_restore_model_says_its_decision_returns
module RestoreRevocation {
  // "none", or the one production rule this instance breaks.
  const defect: str
  // The grant rows there are: 1 and 2 on the scope, 3 and 4 on MAIN, 5 and 6
  // on the fork.
  const KEYS: Set[int]

  // One grant row. `who` is 0 for no row, 1 for the person, 2 for the group.
  // `glass` marks one written under emergency access to its branch.
  type Grant = { who: int, deny: bool, r: bool, w: bool, glass: bool }
  type Rights = { r: bool, w: bool }
  // A fork reads each `shared` row as MAIN held it when it forked, through
  // its ceiling, until it writes its own.
  type Authority = {
    active: bool, member: bool, spent: bool, forked: bool,
    rows: int -> Grant, shared: Set[int], ceiling: Rights,
  }
  // What an inspection answers: the point, the last position compared and
  // the counts.
  type Report = {
    at: int, through: int, principals: int, memberships: int, grants: int,
    nonces: int, inapplicable: int,
  }
  // What one commit leaves: the `changed` rows take what `rows` says.
  type Commit = {
    active: bool, member: bool, spend: bool, changed: Set[int], rows: int -> Grant,
  }
  type St = {
    // What the schema's one rule does by membership: "none", "allows" or
    // "withholds" `r` on the scope.
    rule: str,
    home: Authority, clock: int,
    point: Authority, at: int,
    read: Report,
    // Ghost: the home moved since the report was read, or none was.
    stale: bool,
    // "" while no child stands, else how its restore was decided.
    mode: str,
    child: Authority,
  }

  pure val FORK = KEYS.filter(k => k > 4)
  pure val PLANES = 0.to(2)
  pure val MODES = Set("refuse", "acknowledge", "apply")
  pure val noRow: Grant = { who: 0, deny: false, r: false, w: false, glass: false }
  // The rows these sets of keys describe. Emergency access is written to a
  // branch, never to a scope.
  pure def rowsOf(r: Set[int], w: Set[int], deny: Set[int], group: Set[int], glass: Set[int]): int -> Grant =
    KEYS.mapBy(k =>
      if (r.contains(k) or w.contains(k)) { who: if (group.contains(k)) 2 else 1,
        deny: deny.contains(k), r: r.contains(k), w: w.contains(k), glass: k > 2 and glass.contains(k) }
      else noRow)
  pure val noReport: Report = { at: -1, through: -1, principals: 0, memberships: 0, grants: 0,
    nonces: 0, inapplicable: 0 }
  pure val nobody: Authority = { active: false, member: false, spent: false, forked: false,
    rows: KEYS.mapBy(_ => noRow), shared: Set(), ceiling: { r: true, w: true } }
  pure def opened(rule: str, a: Authority): St = { rule: rule, home: a, clock: 0, point: a, at: 0,
    read: noReport, stale: true, mode: "", child: nobody }

  pure def isAllow(g: Grant): bool = g.who != 0 and not(g.deny)
  pure def isDeny(g: Grant): bool = g.who != 0 and g.deny
  pure def count(b: bool): int = if (b) 1 else 0

  // What `effective` reads of a row the fork shares.
  pure def clamp(g: Grant, most: Rights): Grant = {
    val left = if (g.deny) g else { ...g, r: g.r and most.r, w: g.w and most.w }
    if (g.glass or not(left.r or left.w)) noRow else left
  }
  // The row as `a` reads it.
  pure def rowAt(a: Authority, k: int): Grant =
    if (a.shared.contains(k)) clamp(a.rows.get(k), a.ceiling) else a.rows.get(k)

  // What the person may do on one plane.
  pure def may(a: Authority, rule: str, plane: int, write: bool): bool = {
    val mine = KEYS.filter(k => (k - 1) / 2 == plane).map(k => rowAt(a, k))
      .filter(g => (g.who == 1 or (g.who == 2 and a.member)) and if (write) g.w else g.r)
    val ruled = plane == 0 and a.member and not(write)
    and {
      a.active,
      plane != 2 or a.forked,
      mine.exists(isAllow) or (ruled and rule == "allows"),
      not(mine.exists(isDeny)),
      not(ruled and rule == "withholds"),
    }
  }

  // The last write of each row compared with the point: whether it withdraws
  // something, whether a row over the point can say so, and that row.
  type Change = { lost: bool, stuck: bool, row: Grant }
  pure def grantChange(was: Grant, is: Grant): Change = {
    pure val keeps = { lost: false, stuck: false, row: was }
    pure val both = { ...was, r: was.r and is.r, w: was.w and is.w, glass: was.glass or is.glass }
    pure val either = { ...was, r: was.r or is.r, w: was.w or is.w, glass: was.glass and is.glass }
    def writes(g: Grant): Change = if (g == was) keeps else { lost: true, stuck: false, row: g }
    if (was == is) keeps
    else if (isAllow(was) and isAllow(is))
      if (defect == "later-allow") writes(is)
      else if (was.who == is.who and (both.r or both.w)) writes(both)
      else writes(noRow)
    else if (isDeny(was) and isDeny(is))
      if (defect == "later-denial") writes(is)
      else if (was.who == is.who) writes(either)
      else { lost: true, stuck: true, row: was }
    else if (isDeny(is)) writes(is)
    else if (isAllow(was)) writes(noRow)
    else if (isDeny(was) and is == noRow and defect == "lifts-denial") { ...keeps, row: noRow }
    else keeps
  }

  type Found = { report: Report, applied: Authority }
  // `LaterRevocations::after`, with the withdrawals written over the point.
  pure def after(w: St): Found = {
    val compared = KEYS.filter(k => and {
      FORK.contains(k) implies w.point.forked,
      defect == "misses-branches" implies k <= 2,
    })
    def pointRow(k: int): Grant =
      if (defect == "unclamped") w.point.rows.get(k) else rowAt(w.point, k)
    val changes = KEYS.mapBy(k =>
      if (compared.contains(k) and rowAt(w.point, k) != rowAt(w.home, k))
        grantChange(pointRow(k), rowAt(w.home, k))
      else { lost: false, stuck: false, row: rowAt(w.point, k) })
    val suspended = w.point.active and not(w.home.active)
    val spent = w.home.spent and not(w.point.spent) and defect != "misses-spends"

    // `Subjects::change`.
    val rule = if (defect == "forgets-rules") "none" else w.rule
    def toGroup(a: Authority, denies: bool): bool = KEYS.exists(k => and {
      FORK.contains(k) implies w.point.forked,
      rowAt(a, k).who == 2, rowAt(a, k).deny == denies,
    })
    val allows = rule == "allows" or toGroup(w.point, false)
    val ended = w.point.member and not(w.home.member)
    val begun = not(w.point.member) and w.home.member
    val left = ended and allows
    val joined = begun and (rule == "withholds" or toGroup(w.home, true)) and defect != "misses-joins"
    val unmade = or {
      left and (rule == "withholds" or toGroup(w.point, true)),
      joined and allows,
    }

    val rewritten = KEYS.filter(k => changes.get(k).row != rowAt(w.point, k))
    { report: {
        at: w.at, through: w.clock,
        principals: count(suspended), memberships: count(left or joined),
        grants: KEYS.filter(k => changes.get(k).lost).size(), nonces: count(spent),
        inapplicable: count(unmade) + KEYS.filter(k => changes.get(k).stuck).size(),
      },
      applied: { ...w.point,
        active: w.point.active and not(suspended),
        member: if ((left or joined) and not(unmade)) w.home.member else w.point.member,
        spent: w.point.spent or spent,
        rows: KEYS.mapBy(k => if (rewritten.contains(k)) changes.get(k).row else w.point.rows.get(k)),
        shared: w.point.shared.exclude(rewritten),
      } }
  }
  pure def quiet(r: Report): bool = r.principals + r.memberships + r.grants + r.nonces == 0

  // `LaterAuthority::admit`, then the child it publishes, if any.
  pure def restored(w: St, mode: str): St = {
    val found = after(w)
    val same = if (defect == "counts-only") { ...w.read, through: w.clock } == found.report
      else w.read == found.report
    val admitted = or {
      quiet(found.report) and mode != "apply",
      mode == "acknowledge" and same,
      mode == "apply" and (found.report.inapplicable == 0 or defect == "publishes-part"),
    }
    if (w.mode != "" or not(admitted)) w
    else { ...w, mode: mode, child: if (mode == "apply") found.applied else w.point }
  }

  // A later home step outdates the child.
  pure def moved(w: St, home: Authority): St = { ...w, home: home, clock: w.clock + 1, stale: true,
    mode: "", child: nobody }
  pure def committed(w: St, e: Commit): St = {
    val a = w.home
    val written = e.changed.filter(k => FORK.contains(k) implies a.forked)
    moved(w, { ...a, active: e.active, member: e.member, spent: a.spent or e.spend,
      rows: KEYS.mapBy(k => if (written.contains(k)) e.rows.get(k) else a.rows.get(k)),
      shared: a.shared.exclude(written) })
  }
  pure def forkedAt(w: St, ceiling: Rights): St = if (w.home.forked) w
    else moved(w, { ...w.home, forked: true, shared: FORK, ceiling: ceiling,
      rows: KEYS.mapBy(k => w.home.rows.get(if (FORK.contains(k)) k - 2 else k)) })
  pure def cutNow(w: St): St = if (w.mode != "") w else { ...w, point: w.home, at: w.clock }
  pure def inspected(w: St): St = if (w.mode != "") w else { ...w, read: after(w).report, stale: false }
  // Whether the child's ledger takes the step-up. The child commits nothing,
  // so asking spends nothing.
  pure def accepts(w: St): bool = w.mode != "" and not(w.child.spent)

  pure def losesAccess(w: St): bool = or {
    tuples(PLANES, Set(false, true)).exists(t =>
      may(w.child, w.rule, t._1, t._2) and not(may(w.home, w.rule, t._1, t._2))),
    w.home.spent and accepts(w),
  }
  // Nothing withdrawn since the point is open in the child.
  pure def undecidedKeeps(w: St): bool = w.mode == "refuse" implies not(losesAccess(w))
  pure def readBefore(w: St): bool =
    (w.mode == "acknowledge" and losesAccess(w)) implies not(w.stale)
  pure def leastAccess(w: St): bool = w.mode == "apply" implies and {
    not(losesAccess(w)),
    tuples(PLANES, Set(false, true)).forall(t =>
      may(w.child, w.rule, t._1, t._2) implies may(w.point, w.rule, t._1, t._2)),
  }
  pure def safe(w: St): bool = undecidedKeeps(w) and readBefore(w) and leastAccess(w)

  var s: St
  // Any authority a home may hold is a point, and any one commit has
  // followed it.
  action init = {
    nondet rule = Set("none", "allows", "withholds").oneOf()
    nondet active = Set(false, true).oneOf()
    nondet member = Set(false, true).oneOf()
    nondet spent = Set(false, true).oneOf()
    nondet forked = Set(false, true).oneOf()
    nondet shared = FORK.powerset().oneOf()
    nondet mostR = Set(false, true).oneOf()
    nondet mostW = Set(false, true).oneOf()
    nondet r = KEYS.powerset().oneOf()
    nondet w = KEYS.powerset().oneOf()
    nondet deny = KEYS.powerset().oneOf()
    nondet group = KEYS.powerset().oneOf()
    nondet glass = KEYS.powerset().oneOf()
    val held = if (forked) KEYS else KEYS.exclude(FORK)
    commitOn(opened(rule, { active: active, member: member, spent: spent, forked: forked,
      rows: rowsOf(r.intersect(held), w.intersect(held), deny, group, glass),
      shared: shared.intersect(held), ceiling: { r: mostR, w: mostW } }))
  }
  action commitOn(from: St): bool = {
    nondet active = Set(false, true).oneOf()
    nondet member = Set(false, true).oneOf()
    nondet spend = Set(false, true).oneOf()
    nondet changed = KEYS.powerset().oneOf()
    nondet r = KEYS.powerset().oneOf()
    nondet w = KEYS.powerset().oneOf()
    nondet deny = KEYS.powerset().oneOf()
    nondet group = KEYS.powerset().oneOf()
    nondet glass = KEYS.powerset().oneOf()
    s' = committed(from, { active: active, member: member, spend: spend, changed: changed,
      rows: rowsOf(r, w, deny, group, glass) })
  }
  action fork = {
    nondet r = Set(false, true).oneOf()
    nondet w = Set(false, true).oneOf()
    s' = forkedAt(s, { r: r, w: w })
  }
  action restore = {
    nondet mode = MODES.oneOf()
    s' = restored(s, mode)
  }
  action step = any {
    commitOn(s), fork, s' = cutNow(s), s' = inspected(s), restore,
  }

  val Safe = safe(s)

  // A loss refuses an undecided restore that has not been read.
  val witnessRefused = not(quiet(after(s).report)) and restored(s, "refuse") == s
  // An operator brings back, knowingly, what was withdrawn.
  val witnessAcknowledged = s.mode == "acknowledge" and losesAccess(s)
  // The archive grew past what was read, though it counts the same.
  val witnessOutgrown = s.stale and s.read.grants == 1 and and {
    { ...s.read, through: s.clock } == after(s).report,
    restored({ ...s, mode: "" }, "acknowledge").mode == "",
  }
  // A child opens something, and less than its point.
  val witnessNarrowed = s.mode == "apply" and PLANES.exists(p =>
    may(s.child, s.rule, p, false) and may(s.point, s.rule, p, true) and not(may(s.child, s.rule, p, true)))
  // Neither version of the membership is safe, so Apply publishes nothing.
  val witnessInapplicable = after(s).report == { ...after(s).report, memberships: 1, grants: 0, inapplicable: 1 }
    and restored({ ...s, mode: "" }, "apply").mode == ""
  // A child turns away a step-up its point had not seen spent.
  val witnessSpent = s.mode == "apply" and not(accepts(s)) and not(s.point.spent)
  // An emergency denial on a fork closes it in the child.
  val witnessForkClosed = s.mode == "apply" and and {
    may(s.point, s.rule, 2, false), not(may(s.child, s.rule, 2, false)),
    FORK.exists(k => rowAt(s.child, k).deny and rowAt(s.child, k).glass),
  }
  // A fork keeps only what its ceiling left of MAIN's allow.
  val witnessClamped = s.mode == "refuse" and s.child.shared.contains(5) and and {
    may(s.child, s.rule, 1, true), may(s.child, s.rule, 2, false), not(may(s.child, s.rule, 2, true)),
  }
}

// Every pair of a point and an end over two rows a plane.
module LaterAuthority { import RestoreRevocation(defect="none", KEYS=1.to(6)).* }
// One row a plane, for longer runs.
module OneRowEach { import RestoreRevocation(defect="none", KEYS=Set(1, 3, 5)).* }

module MissesSpends { import RestoreRevocation(defect="misses-spends", KEYS=Set(1, 3, 5)).* }
module MissesJoins { import RestoreRevocation(defect="misses-joins", KEYS=Set(1, 3, 5)).* }
module ForgetsRules { import RestoreRevocation(defect="forgets-rules", KEYS=Set(1, 3, 5)).* }
module MissesBranches { import RestoreRevocation(defect="misses-branches", KEYS=Set(1, 3, 5)).* }
module TakesLaterAllow { import RestoreRevocation(defect="later-allow", KEYS=Set(1, 3, 5)).* }
module TakesLaterDenial { import RestoreRevocation(defect="later-denial", KEYS=Set(1, 3, 5)).* }
module LiftsDenial { import RestoreRevocation(defect="lifts-denial", KEYS=Set(1, 3, 5)).* }
module ReadsUnclamped { import RestoreRevocation(defect="unclamped", KEYS=Set(1, 3, 5)).* }
module PublishesPart { import RestoreRevocation(defect="publishes-part", KEYS=Set(1, 3, 5)).* }
module AcknowledgesCounts { import RestoreRevocation(defect="counts-only", KEYS=Set(1, 3, 5)).* }

// Replays the traces real homes, archives and children recorded through
// `crates/worth-home/tests/suite/later_revocations/restored_access.rs`.
module RestoreRevocationTrace {
  import RestoreRevocation(defect="none", KEYS=1.to(6)) as Model

  // `rule` is the schema's, `active` to `g6` are the authority a commit
  // leaves, and `most` is a fork's ceiling. A row is coded by its rights
  // from 1 to 3, then 4 for a denial, 8 for the group and 16 for glass.
  // `home0` to `home2` and `child0` to `child2` are the rights the person
  // holds on the scope, MAIN and the fork.
  type State = {
    op: str, rule: str, active: bool, member: bool, spend: bool,
    g1: int, g2: int, g3: int, g4: int, g5: int, g6: int, most: int,
    through: int, principals: int, memberships: int, grants: int, nonces: int, inapplicable: int,
    home0: int, home1: int, home2: int, born: bool, child0: int, child1: int, child2: int,
    accepts: bool,
  }
  var model: Model::St
  var trace: State

  pure def holds(code: int, bit: int): bool = (code / bit) % 2 == 1
  pure def coded(code: int): Model::Grant = if (code == 0) Model::noRow else { r: holds(code, 1),
    w: holds(code, 2), deny: holds(code, 4), who: if (holds(code, 8)) 2 else 1, glass: holds(code, 16) }
  pure def rights(w: Model::St, a: Model::Authority, plane: int): int =
    (if (Model::may(a, w.rule, plane, false)) 1 else 0) + (if (Model::may(a, w.rule, plane, true)) 2 else 0)
  pure def observe(w: Model::St, o: State): State = {
    // A restore, admitted or not, answers the report an inspection does.
    val found = if (Model::MODES.union(Set("inspect")).contains(o.op)) Model::after({ ...w, mode: "" }).report
      else { ...Model::noReport, through: 0 }
    { ...o, through: found.through, principals: found.principals, memberships: found.memberships,
      grants: found.grants, nonces: found.nonces, inapplicable: found.inapplicable,
      home0: rights(w, w.home, 0), home1: rights(w, w.home, 1), home2: rights(w, w.home, 2),
      born: w.mode != "", child0: rights(w, w.child, 0), child1: rights(w, w.child, 1),
      child2: rights(w, w.child, 2), accepts: Model::accepts(w) }
  }
  pure val opening: State = { op: "open", rule: "none", active: false, member: false, spend: false,
    g1: 0, g2: 0, g3: 0, g4: 0, g5: 0, g6: 0, most: 0, through: 0, principals: 0, memberships: 0,
    grants: 0, nonces: 0, inapplicable: 0, home0: 0, home1: 0, home2: 0, born: false, child0: 0,
    child1: 0, child2: 0, accepts: false }
  action start = all {
    model' = Model::opened("none", Model::nobody),
    trace' = observe(Model::opened("none", Model::nobody), opening),
  }
  action init = start
  action step = all { model' = model, trace' = trace }
  action replay(o: State): bool = {
    val rows = [o.g1, o.g2, o.g3, o.g4, o.g5, o.g6]
    val commit = { active: o.active, member: o.member, spend: o.spend,
      rows: Model::KEYS.mapBy(k => coded(rows[k - 1])),
      changed: Model::KEYS.filter(k => Model::rowAt(model.home, k) != coded(rows[k - 1])) }
    // Every other step sets the last child aside.
    val alone = { ...model, mode: "", child: Model::nobody }
    val after = if (o.op == "open") Model::opened(o.rule, Model::nobody)
      else if (o.op == "commit") Model::committed(model, commit)
      else if (o.op == "fork") Model::forkedAt(model, { r: holds(o.most, 1), w: holds(o.most, 2) })
      else if (o.op == "cut") Model::cutNow(alone)
      else if (o.op == "inspect") Model::inspected(alone)
      else Model::restored(alone, o.op)
    all { model' = after, trace' = observe(after, o) }
  }
  def matches(o: State): bool = trace == o and Model::safe(model)
}
