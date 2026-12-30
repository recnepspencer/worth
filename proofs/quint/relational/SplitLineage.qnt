// Assumptions & Code-Path Map
// System guarantee. Safe combines NoCrossParentMix, NoIdentityTheft,
// NoLiveAliasing, ReplacementStartsFresh, ExactRestoration and WaveInvariance. A unique
// history can migrate. Ambiguous histories must leave both shelves alone.
// Modeled Rust paths and assumptions
// - Two subjects share one disclosure owner, output, table, scheme and key w.
//   Environment supplies two distinct authored births and two typed sides.
//   crates/worth-relational/src/commit/emissions/birth.rs::bind binds them.
//   crates/worth-relational/src/naming/split.rs::Record::split_grammar
//   makes (parent, side) a child identity. We assume collision-free names.
// - Each split creates both sides once. Absence after a split means retired
//   in this closed world. crates/worth-relational/src/naming/gates.rs::suppressed_sides
//   and crates/worth-relational/src/commit/tx_naming.rs::Tx::retired_entity
//   provide the disclosed, unconsumed candidates (ReuseLiveSide). The live pool includes
//   dropped rows through both waves (witnessWavePair and witnessWaveSingle).
// - crates/worth-relational/src/commit/emissions/split.rs::Pending::returning_sides
//   reads the opening pool and only local sibling evidence. The resolver in
//   crates/worth-relational/src/kernel/split_lineage.rs (resolve_split) decides all missing
//   slots together (RemoteSiblingTieBreak, RemoteSiblingVeto, witnessRemoteReturn,
//   IndependentSideResolve,
//   SkipReplacementGuard, witnessHandback, witnessAmbiguous, witnessReplacement).
// - crates/worth-relational/src/commit/emissions/handoff.rs::Pending::left
//   supplies a compatible local departure before retirement lookup.
//   crates/worth-relational/src/commit/emissions/write.rs::Context::claim
//   reclaims that holder. IgnoreDepartingLocalSiblingMutant drops both facts.
//   The intermediate wave has no externally visible commit. The transient
//   unrelated output is omitted. Ghost fields remember the last decision,
//   its pre-state obligations and the ordered two-shelf handback.
// Unmodeled Rust paths include import, merges, nested splits, consumed
// descendants, renewable ordinal allocation, disclosure changes, persistence,
// and scheduling beyond this two-wave drop. Reset in replay opens a new Home.
// ITF trace split_lineage.itf.json
// Rust witnesses:
//   crates/worth-query-host/tests/suite/keyed_outputs/cross_subject_names/quint_traces.rs::split_lineage_matches_committed_lives
module SplitLineage {
  const defect: str
  // Each slot holds 0 (absent), 1 (first life) or 2 (second life).
  // A child life is the pair of this number and its side, never its shelf.
  type Shelf = { w: int, one: int, two: int }
  type St = { zero: Shelf, other: Shelf, first: bool, second: bool,
    refusal: int, theft: bool, exact: bool, fresh: bool, waveOk: bool,
    pairedWave: bool, returned: bool, handback: bool, last: str }
  pure val empty: Shelf = { w: 0, one: 0, two: 0 }
  pure val initial: St = { zero: empty, other: empty, first: false, second: false,
    refusal: 0, theft: false, exact: true, fresh: true, waveOk: true,
    pairedWave: false, returned: false, handback: false, last: "reset" }
  pure def pair(p: int): Shelf = { w: 0, one: p, two: p }
  pure def at(st: St, i: int): Shelf = if (i == 0) st.zero else st.other

  pure def allowed(st: St, i: int, op: str): bool = {
    val here = at(st, i)
    val away = at(st, 1-i)
    (i == 0 or i == 1) and
      (if (op == "birth") here == empty and
            (if (i == 0) not(st.first) else not(st.second) and away.w != 2)
        else if (op == "replace_parent") i == 0 and st.first and not(st.second)
            and here == empty and away == empty
        else if (op == "split") here.w != 0
        else if (op == "suppress_side") here.one != 0 and here.two != 0
        else if (op == "suppress_all") here.one != 0 or here.two != 0
        else if (op == "restore_one") here.w == 0 and here.one == 0
        else if (op == "restore_plan") here.w == 0 and (here.one == 0 or here.two == 0)
        else if (op == "wave_drop_then_restore") here.one == 0 and here.two != 0
        else false)
  }

  // Independent of wave placement and of the resolver's tie breaking.
  // Every demanded side must either stay here under p or be absent everywhere.
  pure def canSupply(h: Shelf, r: Shelf, p: int, born: bool, both: bool): bool =
    born and h.w == 0 and r.w == 0
      and (h.one == p or (h.one == 0 and r.one != p))
      and (h.two == p or (h.two == 0 and (not(both) or r.two != p)))

  // The live set is fixed at the opening of the commit. A wave can move a
  // sibling from held to left, but cannot turn it into a retired candidate.
  pure def decide(st: St, i: int, op: str): St = {
    val here = at(st, i)
    val away = at(st, 1-i)
    val wave = op == "wave_drop_then_restore"
    val split = op == "split"
    val restore = wave or op == "restore_one" or op == "restore_plan"
    val held = if (wave) empty else here
    val left = if (wave and defect != "ignoreLeft") here else empty
    val sibling = if (held.one != 0) held.one else if (held.two != 0) held.two else left.two
    val local = if (defect == "veto" and sibling == 0) away.two else sibling
    val needOne = held.one == 0
    val needTwo = op != "restore_one" and held.two == 0 and left.two == 0
    val blocked = here.w != 0 or away.w != 0
    val allow = not(blocked) or defect == "skipGuard"
    val oneA = st.first and here.one != 1 and (away.one != 1 or defect == "reuse")
    val oneB = st.second and here.one != 2 and away.one != 2
    val twoA = st.first and here.two != 1 and away.two != 1
    val twoB = st.second and here.two != 2 and away.two != 2
    val fitA = allow and local != 2 and (not(needOne) or oneA) and (not(needTwo) or twoA)
    val fitB = allow and local != 1 and (not(needOne) or oneB) and (not(needTwo) or twoB)
    val unique = if (fitA == fitB) 0 else if (fitA) 1 else 2
    // The bad heuristic breaks a side-1 tie using a remote side-2 holder.
    val remote = defect == "remote" and oneA and oneB and away.two != 0 and local == 0
    val perSide = defect == "independent" and local == 0
    // Independently taking the first available life for each side can mix parents.
    val firstPick = if (remote) away.two else if (not(perSide)) unique
      else if (oneA) 1 else if (oneB) 2 else 0
    val secondPick = if (not(perSide)) unique else if (twoA) 1 else if (twoB) 2 else 0
    val plan = { w: 0, one: if (needOne) firstPick else here.one,
      two: if (needTwo) secondPick else here.two }
    val accepted = allow and plan.one != 0 and (op == "restore_one" or plan.two != 0)
    val after = if (op == "birth") { ...empty, w: i+1 }
      else if (op == "replace_parent") { ...empty, w: 2 }
      else if (op == "suppress_side") { ...here, one: 0 }
      else if (op == "suppress_all") empty
      else if (accepted) plan
      else if (split) pair(here.w)
      else here
    val zero = if (i == 0) after else away
    val other = if (i == 0) away else after
    val refused = if (restore and not(accepted)) (if (fitA and fitB) 2 else 1) else 0
    // Independent single-wave oracle: an existing side 2 fixes the only
    // possible parent. If its mate is live elsewhere, the plan must fail.
    val waveCan = not(blocked) and away.one != here.two
    val legalA = canSupply(here, away, 1, st.first, op != "restore_one")
    val legalB = canSupply(here, away, 2, st.second, op != "restore_one")
    val partial = { w: 0, one: 0, two: 1 }
    { zero: zero, other: other,
      first: st.first or (split and here.w == 1),
      second: st.second or (split and here.w == 2),
      refusal: refused,
      theft: (restore and accepted and (legalA == legalB or after.one != (if (legalA) 1 else 2)
        or (after.two != 0 and after.two != after.one)))
        or (split and after != pair(here.w)),
      exact: not(restore) or refused == (if (legalA and legalB) 2 else if (legalA or legalB) 0 else 1),
      fresh: not(split) or after == pair(here.w),
      waveOk: not(wave) or (accepted == waveCan and after == (if (waveCan) pair(here.two) else here)),
      pairedWave: wave and i == 0 and here == partial and away == empty and st.second,
      returned: op == "restore_plan" and i == 1 and here == empty and away == partial and after == pair(2),
      handback: st.returned and i == 0 and op == "restore_plan" and zero == pair(1) and other == pair(2),
      last: op }
  }

  pure def coherent(h: Shelf): bool = h.one == 0 or h.two == 0 or h.one == h.two
  pure def distinct(x: int, y: int): bool = x == 0 or x != y
  pure def noAlias(t: St): bool = distinct(t.zero.w, t.other.w)
    and distinct(t.zero.one, t.other.one) and distinct(t.zero.two, t.other.two)

  var s: St
  action init = s' = initial
  action step = {
    nondet i = Set(0, 1).oneOf()
    nondet op = Set("birth", "split", "suppress_side", "suppress_all", "replace_parent",
      "restore_one", "restore_plan", "wave_drop_then_restore").oneOf()
    all { allowed(s, i, op), s' = decide(s, i, op) }
  }
  val NoCrossParentMix = coherent(s.zero) and coherent(s.other)
  val NoIdentityTheft = not(s.theft)
  val NoLiveAliasing = noAlias(s)
  val ReplacementStartsFresh = s.fresh
  val ExactRestoration = s.exact
  val WaveInvariance = s.waveOk
  val WavePairInvariance = not(s.pairedWave) or WaveInvariance
  val Safe = NoCrossParentMix and NoIdentityTheft and NoLiveAliasing
    and ReplacementStartsFresh and WaveInvariance and ExactRestoration
  val witnessHandback = s.handback
  val witnessRemoteReturn = s.last == "restore_one" and s.zero == pair(1)
    and s.other.one == 2 and s.other.two == 0 and s.refusal == 0
  val witnessAmbiguous = s.refusal == 2 and s.zero.two == 1 and s.other == empty
  val witnessReplacement = s.last == "split" and s.first and s.zero == pair(2) and s.other == empty
  val witnessWave = s.last == "wave_drop_then_restore" and s.zero == pair(1) and s.other == empty and s.refusal == 0
  val witnessWavePair = witnessWave and s.pairedWave
  val witnessWaveSingle = witnessWave and not(s.second)
}

module Restores { import SplitLineage(defect = "").* }
module ReuseLiveSide { import SplitLineage(defect = "reuse").* }
module RemoteSiblingVeto { import SplitLineage(defect = "veto").* }
module RemoteSiblingTieBreak { import SplitLineage(defect = "remote").* }
module IndependentSideResolve { import SplitLineage(defect = "independent").* }
module SkipReplacementGuard { import SplitLineage(defect = "skipGuard").* }
module IgnoreDepartingLocalSiblingMutant { import SplitLineage(defect = "ignoreLeft").* }

module SplitTrace {
  import SplitLineage(defect = "").*
  type State = { op: str, shelf: int, p: int, q: int, a: int, b: int, c: int, d: int, refusal: int, first: bool, second: bool }
  action start = init
  action replay(o: State): bool = if (o.op == "reset") start
    else all { allowed(s, o.shelf, o.op), s' = decide(s, o.shelf, o.op) }
  def matches(o: State): bool = and {
    Safe, s.last == o.op, s.refusal == o.refusal,
    s.first == o.first, s.second == o.second,
    s.zero == { w: o.p, one: o.a, two: o.b },
    s.other == { w: o.q, one: o.c, two: o.d },
  }
}
