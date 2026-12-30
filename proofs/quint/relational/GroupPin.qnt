// Assumptions & Code-Path Map
// GroupReads.Safe: only a head-issued pin on a continuous branch can
// disclose the selected snapshot's pair. No denied probe. Discard even
// errors on a release race. Rust replay in
// crates/worth-home/tests/suite/quint_traces/groups.rs.
// crates/worth-query-host/src/disclose/pinned.rs Pinned::disclosed/refenced and
// crates/worth-relational/src/commit/root.rs branch_commit: reachability is weaker
// than origin (RetroactivePin, witnessSecond, witnessTip).
// crates/worth-relational/src/git/transition.rs transition and
// crates/worth-relational/src/commit/stage.rs stage: rewinds include fast-forward
// (AllowsABA, witnessABA). crates/worth-relational/src/rows/space.rs range_stamp
// and crates/worth-relational/src/view/mod.rs ReadView::disclose_commit:
// CheckCountOnly (witnessReplacement), CheckNewestOnly (witnessOlderDeletion),
// OldPlacement, ProbeHidden, SelectedOnly, LatestValue (witnessScope,
// witnessHidden, witnessMovedOut, witnessRetained).
// crates/worth-relational/src/view/posture.rs ReadView::posture is only part of
// the required release check (MissesGeneration, MissesRevocation, witnessRace,
// witnessRevoked). See GroupSum.md for assumptions, paths and omissions.
// Environment: authenticated principal, exact immutable snapshot handles
// from GroupPublication, fixed owner/branch identity until removal, one
// current grant with expiry folded into posture. No writer or media faults.
// Ghost continuous and raced track history independently of stamps.
//
// ITF trace group_pin.itf.json
// Rust witnesses:
//   crates/worth-home/tests/suite/quint_traces/groups.rs::group_pin_observes_a_deleted_older_edge_and_revocation
module GroupPin {
  const defect: str
  // Finite personal history. 0 empty, 1 A7, 2 A8, 3 merged A8 at 70,
  // 4 deleted A, 5 class moved, 6 B7 on sibling, 7 merge retaining A7,
  // 8 owner removed, 9 same-count replacement B7, 10 repriced A7,
  // 11 A7 then B7, 12 only B7 after deleting older A.
  // 6 and 7 have equal local range stamps but different member identities.
  pure def members(h: int): { a: bool, b: bool } = {
    a: h == 1 or h == 2 or h == 3 or h == 5 or h == 7 or h == 10 or h == 11,
    b: h == 6 or h == 9 or h == 11 or h == 12
  }
  pure def one(live: bool): int = if (live) 1 else 0
  // Incoming via covers both pockets. A's edge has stamp 1. Only the
  // sibling created B at stamp 1. Deleting A leaves B's stamp untouched.
  pure def edgeCount(h: int): int = one(members(h).a) + one(members(h).b)
  pure def newest(h: int): int =
    if (members(h).b and h != 6) 2 else one(members(h).a or members(h).b)
  type Answer = { status: str, count: int, sum: int, probe: bool }
  pure def denied(reason: str): Answer = { status: reason, count: 0, sum: 0, probe: false }
  pure def answer(h: int): Answer = {
    val a = members(h).a and h != 2 and h != 3
    val b = members(h).b
    { status: "ok", count: one(a) + one(b), probe: true,
      sum: one(a) * (if (h == 10) 70 else 100) - one(b) * 60 }
  }

  type St = { head: int, prior: int, redo: bool, branch: bool, generation: int,
    rewinds: int, granted: bool, local: bool, posture: int, selected: int, origin: bool, basis: int,
    reading: bool, atBranch: bool, atHead: int, atGen: int, atAuth: int, held: Answer, out: Answer,
    continuous: bool, raced: bool, last: str }
  pure val initial: St = { head: 0, prior: -1, redo: false, branch: true, generation: 0,
    rewinds: 0, granted: true, local: false, posture: 0, selected: -1, origin: false, basis: 0,
    reading: false, atBranch: true, atHead: 0, atGen: 0, atAuth: 0, held: denied("none"),
    out: denied("none"), continuous: false, raced: false, last: "start" }

  pure def changes(h: int): Set[str] =
    if (h == 0) Set("birth", "remove")
    else if (h == 1) Set("move", "delete", "scope", "replace", "combine", "forward", "price", "addB")
    else if (h == 2) Set("merge")
    else if (h == 11) Set("deleteA")
    else Set()
  pure def choices(s: St): Set[str] =
    if (not(s.branch)) (if (s.reading) Set("release") else if (s.selected >= 0) Set("read") else Set("idle"))
    else changes(s.head)
      .union(if (s.reading) Set("release") else Set("pin"))
      .union(if (s.selected >= 0 and not(s.reading)) Set("read") else Set())
      .union(if (s.prior < 0) Set() else if (s.redo) Set("redo") else Set("undo"))
      .union(if (s.redo and not(s.reading)) Set("tip") else Set())
      .union(if (s.head == 7 and not(s.reading)) Set("second") else Set())
      .union(Set("grant", "restrict", "drop", "sharing"))

  pure def destination(op: str): int =
    if (op == "birth") 1 else if (op == "move") 2 else if (op == "merge") 3
    else if (op == "delete") 4 else if (op == "scope") 5 else if (op == "combine") 7
    else if (op == "remove") 8 else if (op == "replace") 9
    else if (op == "addB") 11 else if (op == "deleteA") 12 else 10

  pure def inspect(s: St): Answer = {
    val p = s.selected
    val h = s.head
    if (not(s.branch)) denied("stale")
    else if (not(s.granted) or p == 8 or h == 8 or
      (s.local and (p == 5 or (h == 5 and defect != "selected"))))
      { ...denied("missing"), probe: defect == "probe" }
    else if (and {
      s.origin or defect == "origin",
      s.basis == s.rewinds or (defect == "aba" and p == h),
      (p == 5) == (h == 5) or defect == "scope",
      edgeCount(p) == edgeCount(h) or defect == "newest",
      newest(p) == newest(h) or defect == "count"
    }) answer(if (defect == "latest") h else p)
    else denied("stale")
  }

  pure def advance(s: St, op: str): St = {
    val n = { ...s, out: denied("none"), last: op }
    if (op == "idle") n
    else if (op == "pin" or op == "tip" or op == "second")
      { ...n, selected: if (op == "pin") s.head else if (op == "tip") s.prior else 6,
        origin: op == "pin", basis: s.rewinds, continuous: op == "pin" }
    else if (op == "read")
      { ...n, reading: true, atBranch: s.branch, held: inspect(s), atGen: s.generation, atHead: s.head,
        atAuth: s.posture, raced: false }
    else if (op == "release") {
      val stable = and {
        s.branch == s.atBranch, s.atHead == s.head,
        s.atGen == s.generation or defect == "posture",
        s.atAuth == s.posture or defect == "grant"
      }
      { ...n, reading: false, out: if (stable)
          s.held else denied("retry") }
    } else if (op == "grant")
      { ...n, granted: not(s.granted), posture: s.posture + 1, raced: s.reading }
    else if (op == "restrict")
      { ...n, local: not(s.local), posture: s.posture + 1, raced: s.reading }
    else if (op == "drop")
      { ...n, branch: false, raced: s.reading }
    else if (op == "sharing")
      { ...n, generation: s.generation + 1, prior: -1, redo: false, raced: s.reading }
    else {
      val travel = op == "undo" or op == "redo"
      val keep = not(travel or op == "forward")
      { ...n, prior: s.head, redo: op == "undo",
        head: if (travel) s.prior else destination(op), generation: s.generation + 1,
        rewinds: if (travel or op == "forward") s.rewinds + 1 else s.rewinds,
        continuous: s.continuous and keep, raced: s.reading }
    }
  }

  // Only pin establishes continuity. The oracle invalidates it by event,
  // independent of the implementation's comparison of local range stamps.
  pure def required(s: St): Answer =
    if (not(s.branch)) denied("stale")
    else if (not(s.granted) or s.selected == 8 or s.head == 8 or
      (s.local and (s.selected == 5 or s.head == 5))) denied("missing")
    else if (not(s.continuous) or members(s.selected) != members(s.head) or
      (s.selected == 5) != (s.head == 5)) denied("stale")
    else answer(s.selected)
  pure def safe(s: St): bool = and {
    s.last != "read" or s.held == required(s),
    s.last != "release" or s.out == (if (s.raced) denied("retry") else required(s))
  }
  var s: St
  action init = s' = initial
  action step = {
    nondet op = choices(s).oneOf()
    s' = advance(s, op)
  }
  val Safe = safe(s)
  val witnessEmpty = s.selected == 0 and s.head == 4 and s.out == answer(0)
  val witnessRetained = s.selected == 1 and s.head == 2 and s.out.sum == 100
  val witnessSecond = s.branch and s.selected == 6 and s.head == 7 and s.out.status == "stale"
  val witnessTip = s.branch and not(s.origin) and s.selected == s.head and s.out.status == "stale"
  val witnessABA = s.origin and s.selected == s.head and s.rewinds == s.basis + 2 and
    s.out.status == "stale" and s.branch
  val witnessReplacement = s.branch and s.selected == 1 and s.head == 9 and s.out.status == "stale"
  val witnessOlderDeletion = and {
    s.selected == 11, s.head == 12, edgeCount(s.selected) == 2, edgeCount(s.head) == 1,
    newest(s.selected) == 2, newest(s.head) == 2,
    s.branch, s.origin, s.continuous, s.basis == s.rewinds,
    s.granted, not(s.local), s.posture == 0,
    s.last == "release", not(s.raced), s.held == denied("stale"), s.out == denied("stale")
  }
  val witnessScope = s.branch and s.selected == 1 and s.head == 5 and s.out.status == "stale"
  val witnessMovedOut = s.selected == 1 and s.head == 5 and s.granted and s.local and
    s.out == denied("missing")
  val witnessHidden = s.branch and not(s.granted) and s.out == denied("missing")
  val witnessRace = s.atHead == s.head and s.atGen != s.generation and
    s.atAuth == s.posture and s.out.status == "retry"
  val witnessRevoked = s.held.status == "ok" and not(s.granted) and s.out.status == "retry"
}
module GroupReads { import GroupPin(defect = "").* }
module RetroactivePin { import GroupPin(defect = "origin").* }
module AllowsABA { import GroupPin(defect = "aba").* }
module CheckCountOnly { import GroupPin(defect = "count").* }
module CheckNewestOnly { import GroupPin(defect = "newest").* }
module OldPlacement { import GroupPin(defect = "scope").* }
module SelectedOnly { import GroupPin(defect = "selected").* }
module ProbeHidden { import GroupPin(defect = "probe").* }
module LatestValue { import GroupPin(defect = "latest").* }
module MissesGeneration { import GroupPin(defect = "posture").* }
module MissesRevocation { import GroupPin(defect = "grant").* }

// Only release projects the result. The retained, unexposed read and
// discarded error are model state. A retry denotes no released value.
module GroupPinTrace {
  import GroupPin(defect = "") as M
  type State = { op: str, branch: bool, head: int, selected: int, granted: bool,
    local: bool, status: str, count: int, sum: int }
  var model: M::St
  action start = model' = M::initial
  action init = start
  action step = model' = model
  action replay(o: State): bool = all {
    M::choices(model).contains(o.op),
    model' = M::advance(model, o.op)
  }
  def matches(o: State): bool = and {
    M::safe(model), model.last == o.op, model.branch == o.branch,
    model.head == o.head, model.selected == o.selected,
    model.granted == o.granted, model.local == o.local,
    model.out.status == o.status, model.out.count == o.count, model.out.sum == o.sum
  }
}

// Assumptions & Code-Path Map
// System guarantee: ExactlyOccupiedChildren, Safe. One line, two addresses,
// atomic replacement of the sole member, and an emitted ticket per child.
// Modeled Rust paths: crates/worth-relational/src/commit/settle/groups.rs
// Groups::close waits on writers and donors (EarlyWriter, EarlyDonor).
// crates/worth-relational/src/commit/emissions/groups.rs collect/close visit both keys (OnlyArrival),
// keep a continuous incarnation (RestartSwap, ReuseEmpty) and retract all
// rows with the old writer (LeakTicket). Generation counts births at A.
// Assumptions: the input fixes one disclosure owner, membership and cutoff.
// The trace reports each committed state, not internal provisional phases.
// Unmodeled Rust paths: persistent row and key codecs, authorization and WAL.
// ITF trace group_subject.itf.json
// Rust witnesses:
//   crates/worth-query-host/tests/suite/stockroom/waves/conformance.rs::occupied_subjects_match_quint
module Occupancy {
  const defect: str
  type St = { op: int, member: int, a: int, b: int, rows: int, life: int, births: int }
  pure val initial: St = { op: 0, member: 0, a: 0, b: 0, rows: 0, life: 0, births: 0 }
  // 1 fill A, 2 move to B, 3 empty, 4 swap A, 5 busy writer, 6 departing donor.
  pure def change(s: St, op: int): St = {
    val member = if (op == 1 or op == 4) 1 else if (op == 2) 2 else if (op == 3) 0 else s.member
    val early = (op == 5 and defect == "writer") or (op == 6 and defect == "donor")
    val result = if (early) 0 else member
    val a = if (result == 1) 1 else if (defect == "old" and result == 2) s.a else 0
    val b = if (result == 2) 1 else 0
    val rows = if (defect == "leak" and a + b == 0) s.rows else a + b
    val born = a == 1 and (s.a == 0 or (op == 4 and defect == "swap"))
    val life = if (born and not(defect == "reuse" and s.life > 0)) s.life + 1 else s.life
    val births = if (s.member != 1 and member == 1) s.births + 1 else s.births
    { op: op, member: member, a: a, b: b, rows: rows, life: life, births: births }
  }
  pure def exact(s: St): bool = and {
    s.a == (if (s.member == 1) 1 else 0), s.b == (if (s.member == 2) 1 else 0),
    s.rows == s.a + s.b, s.life == s.births
  }
  var state: St
  action init = state' = initial
  action step = {
    nondet op = Set(1,2,3,4,5,6).oneOf()
    state' = change(state,op)
  }
  val ExactlyOccupiedChildren = exact(state)
  val Safe = ExactlyOccupiedChildren
  val witnessSwap = state.op == 4 and state.life == 1 and state.a == 1
  val witnessMove = state.op == 2 and state.life > 0 and state.b == 1
  val witnessRetire = state.op == 3 and state.life > 0 and state.rows == 0
  val witnessReentry = state.life == 2 and state.a == 1
  val witnessWriter = state.op == 5 and state.a == 1
  val witnessDonor = state.op == 6 and state.b == 1
}
module ManagedGroups { import Occupancy(defect = "").* }
module OnlyArrival { import Occupancy(defect = "old").* }
module LeakTicket { import Occupancy(defect = "leak").* }
module RestartSwap { import Occupancy(defect = "swap").* }
module ReuseEmpty { import Occupancy(defect = "reuse").* }
module EarlyWriter { import Occupancy(defect = "writer").* }
module EarlyDonor { import Occupancy(defect = "donor").* }
module OccupancyTrace {
  import Occupancy(defect = "") as M
  type Observation = { op: int, a: int, b: int, rows: int, life: int }
  var model: M::St
  action start = model' = M::initial
  action init = start
  action step = model' = model
  action replay(o: Observation): bool = all {
    Set(1,2,3,4).contains(o.op),
    model' = M::change(model,o.op)
  }
  def matches(o: Observation): bool = and {
    M::exact(model), o.op == model.op, o.a == model.a, o.b == model.b,
    o.rows == model.rows, o.life == model.life
  }
}
