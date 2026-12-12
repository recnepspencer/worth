// Assumptions & Code-Path Map
// GroupReads.Safe: only a head-issued pin on a continuous branch can
// disclose the selected snapshot's pair. No denied probe. Discard even
// errors on a release race. Proposed group check, no Rust binding yet.
// crates/worth-query-host/src/disclose/pinned.rs Pinned::disclosed/refenced
// and worth-relational/src/commit/root.rs branch_commit: reachability is
// weaker than origin (RetroactivePin, witnessSecond, witnessTip).
// git/transition.rs transition and commit/stage.rs stage: rewinds include
// fast-forward (AllowsABA, witnessABA). rows/space.rs range_stamp and
// view/mod.rs ReadView::disclose_commit: CheckCountOnly, OldPlacement,
// ProbeHidden, SelectedOnly, LatestValue (witnessReplacement, witnessScope, witnessHidden, witnessMovedOut,
// witnessRetained). view/posture.rs ReadView::posture is only part of the
// required release check (MissesGeneration, MissesRevocation, witnessRace,
// witnessRevoked). See GroupSum.md for assumptions, paths and omissions.
// Environment: authenticated principal, exact immutable snapshot handles
// from GroupPublication, fixed owner/branch identity until removal, one
// current grant with expiry folded into posture. No writer or media faults.
// Ghost continuous and raced track history independently of stamps.
module GroupPin {
  const defect: str
  // Finite personal history. 0 empty, 1 A7, 2 A8, 3 merged A8 at 70,
  // 4 deleted A, 5 class moved, 6 B7 on sibling, 7 merge retaining A7,
  // 8 owner removed, 9 same-count replacement B7, 10 repriced A7.
  // 6 and 7 have equal local range stamps but different member identities.
  pure def member(h: int): int =
    if (h == 0 or h == 4 or h == 8) 0 else if (h == 6 or h == 9) 2 else 1
  pure def newest(h: int): int = if (h == 9) 2 else if (member(h) == 0) 0 else 1
  pure def present(h: int): bool = member(h) != 0
  pure def inSeven(h: int): bool = present(h) and h != 2 and h != 3
  pure def value(h: int): int =
    if (not(inSeven(h))) 0 else if (member(h) == 2) -60 else if (h == 10) 70 else 100
  type Answer = { status: str, count: int, sum: int, probe: bool }
  pure def denied(reason: str): Answer = { status: reason, count: 0, sum: 0, probe: false }
  pure def answer(h: int): Answer =
    { status: "ok", count: if (inSeven(h)) 1 else 0, sum: value(h), probe: true }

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
    else if (h == 1) Set("move", "delete", "scope", "replace", "combine", "forward", "price")
    else if (h == 2) Set("merge")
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
    else if (op == "remove") 8 else if (op == "replace") 9 else 10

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
      present(p) == present(h),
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
    else if (not(s.continuous) or member(s.selected) != member(s.head) or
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
