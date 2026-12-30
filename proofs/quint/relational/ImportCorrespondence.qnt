// Assumptions & Code-Path Map
// NoSilentRebind and CertifiedSyncPreserved cover one owner/key and three
// branches for eight transitions. A holder is named by its birth commit.
// Unary edits preserving a holder are contracted except for the new source
// posting before a sync. Independent target edits prevent fast-forward.
// past and edges give CommitGraph::merge_bases (crates/worth-relational/src/git/history.rs). reach and
// ids are the inductive summaries of HolderWalk in crates/worth-relational/src/commit/emissions/import.rs. Each immutable merge records the union
// only if its own parents pass fresh_pair or accepted. These summaries are
// derived in topological order here and recomputed on demand in Rust.
// crates/worth-relational/src/kernel/withdrawal.rs::accepted_correspondence requires both exact base
// sets. Mutants omit preservation, inherited bridges or prior placement.
// Environment chooses merge directions and a fork/withdrawal schedule.
// Ghost retired tracks the actual withdrawal independently of reachability.
// ITF trace import_correspondence.itf.json
// Rust witnesses:
//   crates/worth-query-host/tests/suite/merge_review_drafts/references/depth.rs::import_correspondence_trace
// The op selects the input.
// Outside scope: disclosure, clocks, other addresses, resource exhaustion,
// physical ID allocation, durability and the choice of individual fields.
module ImportCorrespondence {
  const defect: str
  type Tip = { head:int, holder:int, past:Set[int], reach:Set[int], ids:Set[int] }
  type State = { n:int, main:Tip, dev:Tip, third:Tip, edges:Set[(int,int)],
                 empty:Set[int], retired:int, refused:bool, unsafeJoin:bool, missed:bool }
  pure val root: Tip = { head:0, holder:0, past:Set(0), reach:Set(), ids:Set() }
  pure val initial: State = { n:0, main:root, dev:root, third:root, edges:Set(),
    empty:Set(0), retired:0, refused:false, unsafeJoin:false, missed:false }

  pure def edit(t:Tip, k:int): Tip = { ...t, head:k, past:t.past.union(Set(k)),
                                            reach:t.reach.union(Set(k)) }
  pure def birth(t:Tip, k:int): Tip = { head:k, holder:k, past:t.past.union(Set(k)),
                                         reach:Set(k), ids:Set(k) }
  pure def withdraw(t:Tip, k:int): Tip = { ...root, head:k, past:t.past.union(Set(k)) }
  pure def join(a:Tip, b:Tip, k:int, bridge:bool): Tip = {
    head:k, holder:a.holder, past:a.past.union(b.past).union(Set(k)),
    reach:a.reach.union(if (bridge) b.reach else Set()).union(Set(k)),
    ids:a.ids.union(if (bridge) b.ids else Set())
  }
  pure def evolve(s:State, op:str): State = {
    val k = 2 * s.n + 1
    val fork = op == "fork"
    val born = op == "dev" or op == "main" or op == "third"
    val drop = op == "withdraw"
    val keep = op == "merge_conflict_keep"
    val pick = op == "pickMain" or op == "pickDev" or op == "pickThird"
    val toDev = op == "dev" or op == "back" or op == "pickDev" or op == "devThird"
    val toThird = op == "third" or op == "through" or keep or op == "thirdMain"
    val a = if (toDev) s.dev else if (toThird) s.third else s.main
    val fromThird = op == "syncThird" or op == "pickThird" or op == "devThird"
    val b = if (fromThird) s.third else if (toDev or keep or op == "thirdMain") s.main else s.dev
    val sync = not(born or drop or fork or keep)
    // Maximal common ancestors are the common nodes with no common child.
    val shared = a.past.intersect(b.past)
    val older = s.edges.filter(e => shared.contains(e._2)).map(e => e._1)
    val occupied = shared.exclude(older).exclude(s.empty)
    val prior = shared.contains(a.holder) or shared.contains(b.holder)
    val fresh = occupied == Set() and (not(prior) or defect == "empty")
    val preserved = occupied.subseteq(a.reach) and occupied.subseteq(b.reach)
    val common = a.ids.intersect(b.ids) != Set()
    val accepted = common and (preserved or defect == "base")
    val allowed = accepted or (fresh and not(pick))
    val bridge = fresh or (accepted and defect != "first")
    val refused = sync and not(allowed)
    val source = if (sync) edit(b,k+1) else b
    val landed = if (born) birth(a,k) else if (drop) withdraw(a,k)
               else if (refused) a else if (pick) edit(a,k)
               else join(a,source,k,not(keep) and bridge)
    val separated = s.retired != 0 and ((a.holder == s.retired and b.past.contains(s.retired))
                     or (b.holder == s.retired and a.past.contains(s.retired)))
    val arcs = (if (sync) Set((b.head,k+1)) else Set())
         .union(if (refused or fork) Set() else Set((a.head,k)))
         .union(if (keep or (sync and not(pick or refused))) Set((source.head,k)) else Set())
    { n:s.n+1, main:if (fork) s.main else if (toDev or toThird) (if (sync and (toDev or op == "thirdMain") and not(fromThird)) source else s.main) else landed,
      dev:if (toDev) landed else if (sync and not(fromThird) and op != "thirdMain") source else s.dev,
      third:if (fork) s.main else if (toThird) landed else if (fromThird) source else s.third,
      edges:s.edges.union(arcs), empty:if (drop) s.empty.union(Set(k)) else s.empty,
      retired:if (drop) a.holder else s.retired, refused:refused,
      unsafeJoin:s.unsafeJoin or (sync and separated and allowed),
      missed:s.missed or (refused and not(separated)) }
  }
  // Cases 0..4 exercise the named positive paths. Case 5 ranges over all
  // six directions twice after a shared partner and chain. Cases 6..8 split at F.
  pure def command(c:int, n:int, anyJoin:str): str =
    if (n == 0) "dev" else if (n == 1) "main"
    else if (c >= 6) {
      if (n == 2) "fork" else if (n == 3) "withdraw"
      else if (c == 8) (if (n == 4) "merge_conflict_keep" else if (n == 5) "main" else "syncThird")
      else if (n == 4) "main" else if (n == 5) "merge_accept"
      else if (n == 6) "through" else if (c == 7) "pickThird" else "syncThird"
    } else if (n == 2) "third"
    else if (c == 5) {
      if (n == 3) "merge_accept" else if (n == 4) "through"
      else if (n == 5) "syncThird" else anyJoin
    }
    else if (c == 4) (if (n == 3) "through" else if (n == 4) "syncThird" else "sync")
    else if (c == 3) (if (n == 3) "back" else "pickMain")
    else if (c == 2 and n > 3) "pickMain"
    else if (c == 1 and n % 2 == 0) "back"
    else if (n == 3) "merge_accept" else "sync"

  var s: State
  var path: int
  action init = all { s' = initial, nondet c = 0.to(8).oneOf()
    path' = c }
  action step = {
    nondet d = Set("sync","back","through","syncThird","devThird","thirdMain").oneOf()
    all { path' = path, s' = if (s.n < 8) evolve(s, command(path,s.n,d)) else s }
  }
  val NoSilentRebind = not(s.unsafeJoin)
  val CertifiedSyncPreserved = not(s.missed)
  val Safe = NoSilentRebind and CertifiedSyncPreserved
  val witnessFour = path == 0 and s.n == 7 and not(s.missed)
  val witnessAlternating = path == 1 and s.n == 6 and not(s.missed)
  val witnessForwardPick = path == 2 and s.n == 5 and not(s.missed)
  val witnessBackPick = path == 3 and s.n == 5 and not(s.missed)
  val witnessChain = path == 4 and s.n == 6 and not(s.missed)
  val witnessWithdrawal = path == 6 and s.n == 8 and s.refused
  val witnessKeep = path == 8 and s.n == 7 and s.refused
}
module Correspondence { import ImportCorrespondence(defect = "").* }
module DropBasePreservationMutant { import ImportCorrespondence(defect = "base").* }
module FreshBridgeOnlyMutant { import ImportCorrespondence(defect = "first").* }
module DropEmptyBasePriorCheckMutant { import ImportCorrespondence(defect = "empty").* }
module ImportTrace {
  import ImportCorrespondence(defect = "") as M
  type Observation = { op:str, main:int, dev:int, third:int, refused:bool }
  var view: M::State
  action start = view' = M::initial
  action init = start
  action step = view' = view
  action replay(o:Observation): bool = view' = M::evolve(view,o.op)
  def matches(o:Observation): bool = and {
    not(view.unsafeJoin), not(view.missed), view.refused == o.refused,
    view.main.holder == o.main, view.dev.holder == o.dev, view.third.holder == o.third,
  }
}
