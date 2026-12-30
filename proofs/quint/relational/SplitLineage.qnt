// Assumptions & Code-Path Map
// System guarantee. Safe combines NoCrossParentMix, NoIdentityTheft,
// NoLiveAliasing, ReplacementStartsFresh, ExactRestoration, WaveInvariance
// NoLiveNameOnErasedRow and FinalClaims. A unique history can migrate. Ambiguous histories must leave both shelves alone.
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
// - For wave_restore_then_drop and wave_restore_then_rename we start with
//   both first children retired and no competing history. The first plan
//   reserves a,b. The second keeps a alone or rebinds both as x,y. The
//   split_revival decision in crates/worth-relational/src/kernel/split_lineage.rs
//   checks reservation occupancy at claim, withdrawal and settlement.
//   crates/worth-relational/src/commit/emissions/handoff.rs::Pending::withdraw_restored
//   releases tentative slots. crates/worth-relational/src/commit/emissions/boundary.rs::Pending::settle
//   selects final plans. crates/worth-relational/src/commit/emissions/names.rs::Pool::apply
//   settles these children via Reservations::settle. liveTwo records the name resolving to shelf 0
//   independently of the final row. EagerWaveReviveMutant publishes both
//   in wave one, leaking b on drop or hiding both retired names on rename.
//   witnessWaveDrop and witnessWaveRename exercise the unmutated paths.
// - rival_drop and borrow_z start after full suppression. The crated shelf
//   i and shelf 1-i both claim the same retired holder before i drops it.
//   rival_final keeps both claims. The auxiliary authored births z and other
//   are distinct from the split. Holder codes 3 and 4 identify their exact
//   names and entities in the trace. The model abstracts physical loan order.
//   crates/worth-relational/src/commit/emissions/reservations.rs::Reservations
//   interns each holder for split_handoff and split_revival. Pending::borrow
//   moves placement. Pending::return_loans restores a surviving lender's
//   image. RefuseTentativeRival and WipeOnUnrelatedBorrow lose the survivor
//   observed by witnessRivalDrop and witnessBorrow. witnessFinalRivals
//   exercises refusal after both final plans retain the same claim.
// Unmodeled Rust paths include import, merges, nested splits, consumed
// descendants, renewable ordinal allocation, disclosure changes, persistence,
// more than two claimants and other wave schedules. Reset in replay opens a new Home.
// The ITF replay compares committed outcomes. In the Storage fixture,
// Pack supplies Holds to Stow, so the inferred schedule runs Stow once
// after Pack closes. The model also explores tentative plans before the
// final plan. Those intermediate reservations are model states only in
// these scenarios. The Rust replay checks the final identities and refusals.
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
    z: int, extra: int, finalOk: bool, liveTwo: int, renamed: bool, pairedWave: bool, returned: bool, handback: bool, last: str }
  pure val empty: Shelf = { w: 0, one: 0, two: 0 }
  pure val initial: St = { zero: empty, other: empty, first: false, second: false,
    refusal: 0, theft: false, exact: true, fresh: true, waveOk: true,
    z: -1, extra: 0, finalOk: true, liveTwo: 0, renamed: false, pairedWave: false, returned: false, handback: false, last: "reset" }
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
        else if (op == "split_with_birth") i == 0 and here.w == 1 and away == empty and st.z == -1
        else if (op == "rival_drop" or op == "rival_final" or op == "borrow_z")
          here == empty and away == empty and st.first and not(st.second)
            and (if (op == "borrow_z") st.z == 0 else st.z == -1)
        else if (op == "split") here.w != 0
        else if (op == "suppress_side") here.one != 0 and here.two != 0
        else if (op == "suppress_all") here.one != 0 or here.two != 0
        else if (op == "restore_one") here.w == 0 and here.one == 0
        else if (op == "restore_plan") here.w == 0 and (here.one == 0 or here.two == 0)
        else if (op == "wave_drop_then_restore") here.one == 0 and here.two != 0
        else if (op == "wave_restore_then_drop" or op == "wave_restore_then_rename")
          i == 0 and here == empty and away == empty and st.first and not(st.second)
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
  pure def ordinary(st: St, i: int, op: str): St = {
    val here = at(st, i)
    val away = at(st, 1-i)
    val wave = op == "wave_drop_then_restore"
    val drop = op == "wave_restore_then_drop"
    val rename = op == "wave_restore_then_rename"
    val tentative = drop or rename
    val split = op == "split" or op == "split_with_birth"
    val restore = tentative or wave or op == "restore_one" or op == "restore_plan"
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
    // Resolve the whole opening plan. On rename the new keys must find
    // both names in the retired index again. On drop only a survives.
    val ready = allow and plan.one != 0 and (op == "restore_one" or plan.two != 0)
    val published = if (tentative and ready and defect == "eager") plan else empty
    val accepted = ready and (not(rename) or published == empty)
    val finalPlan = if (drop) { ...plan, two: 0 } else plan
    val after = if (op == "birth") { ...empty, w: i+1 }
      else if (op == "replace_parent") { ...empty, w: 2 }
      else if (op == "suppress_side") { ...here, one: 0 }
      else if (op == "suppress_all") empty
      else if (accepted) finalPlan
      else if (split) pair(here.w)
      else here
    val zero = if (i == 0) after else away
    val liveTwo = if (drop and published.two != 0) published.two else zero.two
    val other = if (i == 0) away else after
    val refused = if (restore and not(accepted)) (if (fitA and fitB) 2 else 1) else 0
    // Independent single-wave oracle: an existing side 2 fixes the only
    // possible parent. If its mate is live elsewhere, the plan must fail.
    val waveCan = not(blocked) and away.one != here.two
    val legalA = canSupply(here, away, 1, st.first, op != "restore_one")
    val legalB = canSupply(here, away, 2, st.second, op != "restore_one")
    val partial = { w: 0, one: 0, two: 1 }
    // The only history in the tentative-wave fixture is first. A single
    // final plan therefore has these exact lives and no refusal.
    val single = if (drop) { ...empty, one: 1 } else pair(1)
    // z = -1 before its birth, 0 when retired, shelf + 1 when placed.
    val z = if (op == "split_with_birth") 1 else if (st.z == i+1) 0 else st.z
    { zero: zero, other: other, z: z, extra: 0, finalOk: true, liveTwo: liveTwo, renamed: rename and accepted,
      first: st.first or (split and here.w == 1),
      second: st.second or (split and here.w == 2),
      refusal: refused,
      theft: (restore and accepted and (legalA == legalB or after.one != (if (legalA) 1 else 2)
        or (after.two != 0 and after.two != after.one)))
        or (split and after != pair(here.w)),
      exact: not(restore) or refused == (if (legalA and legalB) 2 else if (legalA or legalB) 0 else 1),
      fresh: not(split) or after == pair(here.w),
      waveOk: if (tentative) accepted and after == single and liveTwo == single.two
        else not(wave) or (accepted == waveCan and after == (if (waveCan) pair(here.two) else here)),
      pairedWave: wave and i == 0 and here == partial and away == empty and st.second,
      returned: op == "restore_plan" and i == 1 and here == empty and away == partial and after == pair(2),
      handback: st.returned and i == 0 and op == "restore_plan" and zero == pair(1) and other == pair(2),
      last: op }
  }

  // Each entry is the set of writers claiming one retired holder.
  // The temporary loan of z cannot withdraw a claim on the split child.
  pure def handoff(st: St, i: int, op: str): St = {
    val borrow = op == "borrow_z"
    val rival = op == "rival_final"
    val both = Set(i, 1-i)
    val firstWave = if (borrow) Set(i) else both
    val zWave = if (borrow) both else Set()
    val early = defect == "earlyRival" and firstWave.size() > 1
    val lost = defect == "wipe" and zWave.size() > 1 and i == 0
    val claims = if (lost) Set() else if (rival or borrow) firstWave else firstWave.exclude(Set(i))
    val zClaims = zWave.exclude(Set(i))
    val failed = early or claims.size() != 1
    val refusal = if (early or claims.size() == 0) 1 else if (claims.size() > 1) 3 else 0
    val child = { ...empty, one: 1 }
    val zero = if (not(failed) and claims.contains(0)) child else empty
    val other = if (not(failed) and claims.contains(1)) child else empty
    val z = if (failed or not(borrow)) st.z else if (zClaims.contains(0)) 1 else 2
    val extra = if (failed or borrow) 0 else i+1
    // Independent single-wave oracle for the final published plans.
    val expected = if (borrow) i else 1-i
    val valid = if (rival) refusal == 3 and zero == empty and other == empty
      else refusal == 0 and zero == (if (expected == 0) child else empty)
        and other == (if (expected == 1) child else empty)
        and (if (borrow) z == 2-i else extra == i+1)
    { ...initial, first: st.first, second: st.second, zero: zero, other: other,
      last: op, refusal: refusal, z: z, extra: extra, finalOk: valid, waveOk: valid }
  }

  pure def decide(st: St, i: int, op: str): St =
    if (op == "rival_drop" or op == "rival_final" or op == "borrow_z") handoff(st, i, op)
    else ordinary(st, i, op)

  pure def coherent(h: Shelf): bool = h.one == 0 or h.two == 0 or h.one == h.two
  pure def distinct(x: int, y: int): bool = x == 0 or x != y
  pure def noAlias(t: St): bool = distinct(t.zero.w, t.other.w)
    and distinct(t.zero.one, t.other.one) and distinct(t.zero.two, t.other.two)

  var s: St
  action init = s' = initial
  action step = {
    nondet i = Set(0, 1).oneOf()
    nondet op = Set("birth", "split", "suppress_side", "suppress_all", "replace_parent",
      "restore_one", "restore_plan", "wave_drop_then_restore",
      "wave_restore_then_drop", "wave_restore_then_rename", "split_with_birth",
      "rival_drop", "rival_final", "borrow_z").oneOf()
    all { allowed(s, i, op), s' = decide(s, i, op) }
  }
  val NoCrossParentMix = coherent(s.zero) and coherent(s.other)
  val NoIdentityTheft = not(s.theft)
  val NoLiveAliasing = noAlias(s)
  val ReplacementStartsFresh = s.fresh
  val ExactRestoration = s.exact
  val NoLiveNameOnErasedRow = s.liveTwo == s.zero.two
  val WaveInvariance = s.waveOk
  val WaveRenameInvariance = s.last != "wave_restore_then_rename" or WaveInvariance
  val WavePairInvariance = not(s.pairedWave) or WaveInvariance
  val FinalClaims = s.finalOk
  val RivalDrop = s.last != "rival_drop" or FinalClaims
  val BorrowPreservesSplit = s.last != "borrow_z" or FinalClaims
  val witnessRivalDrop = s.last == "rival_drop" and s.other.one == 1 and s.extra == 1
  val witnessBorrow = s.last == "borrow_z" and s.zero.one == 1 and s.z == 2
  val witnessFinalRivals = s.last == "rival_final" and s.refusal == 3
  val Safe = FinalClaims and NoCrossParentMix and NoIdentityTheft and NoLiveAliasing
    and ReplacementStartsFresh and WaveInvariance and ExactRestoration and NoLiveNameOnErasedRow
  val witnessHandback = s.handback
  val witnessRemoteReturn = s.last == "restore_one" and s.zero == pair(1)
    and s.other.one == 2 and s.other.two == 0 and s.refusal == 0
  val witnessAmbiguous = s.refusal == 2 and s.zero.two == 1 and s.other == empty
  val witnessReplacement = s.last == "split" and s.first and s.zero == pair(2) and s.other == empty
  val witnessWave = s.last == "wave_drop_then_restore" and s.zero == pair(1) and s.other == empty and s.refusal == 0
  val witnessWaveDrop = s.last == "wave_restore_then_drop" and s.zero == { ...empty, one: 1 }
    and s.liveTwo == 0 and s.refusal == 0
  val witnessWaveRename = s.last == "wave_restore_then_rename" and s.renamed
    and s.zero == pair(1) and s.refusal == 0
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

module EagerWaveReviveMutant { import SplitLineage(defect = "eager").* }

module RefuseTentativeRival { import SplitLineage(defect = "earlyRival").* }
module WipeOnUnrelatedBorrow { import SplitLineage(defect = "wipe").* }

module SplitTrace {
  import SplitLineage(defect = "").*
  type State = { op: str, shelf: int, p: int, q: int, a: int, b: int, c: int, d: int,
    x: int, y: int, z0: int, z1: int, o0: int, o1: int, liveTwo: int, refusal: int, first: bool, second: bool }
  action start = init
  action replay(o: State): bool = if (o.op == "reset") start
    else all { allowed(s, o.shelf, o.op), s' = decide(s, o.shelf, o.op) }
  def matches(o: State): bool = and {
    Safe, s.last == o.op, s.refusal == o.refusal,
    s.first == o.first, s.second == o.second,
    s.liveTwo == o.liveTwo,
    o.z0 == (if (s.z == 1) 3 else 0), o.z1 == (if (s.z == 2) 3 else 0),
    o.o0 == (if (s.extra == 1) 4 else 0), o.o1 == (if (s.extra == 2) 4 else 0),
    if (s.renamed) o.a == 0 and o.b == 0 and s.zero == { w: o.p, one: o.x, two: o.y }
      else o.x == 0 and o.y == 0 and s.zero == { w: o.p, one: o.a, two: o.b },
    s.other == { w: o.q, one: o.c, two: o.d },
  }
}
