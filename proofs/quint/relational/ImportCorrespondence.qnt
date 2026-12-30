// Assumptions & Code-Path Map
// NoSilentRebind and CertifiedSyncPreserved cover one owner/key and three
// branches for ten transitions. A holder is named by its birth commit.
// Unary edits preserving a holder are contracted except for the new source
// posting before a sync. Independent target edits prevent fast-forward.
// past and edges give CommitGraph::merge_bases (crates/worth-relational/src/git/history.rs). reach and
// ids are the inductive summaries of HolderWalk in crates/worth-relational/src/commit/emissions/import/search.rs.
// Each immutable merge records the union
// only if its own parents pass the fresh or certified decision. These summaries are
// derived in topological order here and recomputed on demand in Rust.
// crates/worth-relational/src/kernel/withdrawal.rs::accepted_correspondence requires exact occupied
// points on both walks and no reached birth in any empty base's past.
// One withdrawal suffices here. The other empty base is the initial root.
// Mutants omit preservation, inherited bridges or all/part of the prior check.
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
  type State = { n:int, universe:Set[int], main:Tip, dev:Tip, third:Tip, edges:Set[(int,int)],
                 withdrawal:int, prior:Set[int], retired:int, refused:bool, unsafeJoin:bool, missed:bool }
  pure val root: Tip = { head:0, holder:0, past:Set(0), reach:Set(), ids:Set() }
  pure val initial: State = { n:0, universe:Set(0), main:root, dev:root, third:root, edges:Set(),
    withdrawal:0, prior:Set(), retired:0, refused:false, unsafeJoin:false, missed:false }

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
  // Each step allocates at most two commit numbers. Project branch sets
  // onto that shared domain so the solver need not duplicate symbolic
  // representations of the same ancestor after every join.
  pure def compact(t:Tip, domain:Set[int]): Tip = {
    ...t, past: domain.intersect(t.past), reach: domain.intersect(t.reach),
    ids: domain.intersect(t.ids)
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
    val bases = shared.exclude(older)
    val occupied = bases.exclude(Set(0,s.withdrawal))
    val reached = if (defect == "endpoints") Set(a.holder,b.holder) else a.ids.union(b.ids)
    val clear = not(bases.contains(s.withdrawal)) or reached.intersect(s.prior) == Set()
    val fresh = occupied == Set() and (clear or defect == "empty")
    val preserved = occupied.subseteq(a.reach) and occupied.subseteq(b.reach)
    val common = a.ids.intersect(b.ids) != Set()
    val accepted = common and (preserved or defect == "base") and (clear or defect == "accepted")
    val allowed = accepted or (fresh and not(pick))
    val bridge = fresh or (accepted and defect != "first")
    val refused = sync and not(allowed)
    val source = if (sync) edit(b,k+1) else b
    val landed = if (born) birth(a,k) else if (drop) withdraw(a,k)
               else if (refused) a else if (pick) edit(a,k)
               else join(a,source,k,not(keep) and bridge)
    // Birth order is independent of the computed maximal bases. In these
    // schedules only MAIN gives birth after the withdrawal, on its own line.
    val separated = s.retired != 0 and (
      (a.ids.contains(s.retired) and b.holder > s.withdrawal)
      or (b.ids.contains(s.retired) and a.holder > s.withdrawal))
    val arcs = (if (sync) Set((b.head,k+1)) else Set())
         .union(if (refused or fork) Set() else Set((a.head,k)))
         .union(if (keep or (sync and not(pick or refused))) Set((source.head,k)) else Set())
    val domain = s.universe.union(Set(k,k+1))
    val main = if (fork) s.main else if (toDev or toThird)
      (if (sync and (toDev or op == "thirdMain") and not(fromThird)) source else s.main) else landed
    val dev = if (toDev) landed else if (sync and not(fromThird) and op != "thirdMain") source else s.dev
    val third = if (fork) s.main else if (toThird) landed else if (fromThird) source else s.third
    { n:s.n+1, universe:domain, main:compact(main,domain),
      dev:compact(dev,domain), third:compact(third,domain),
      edges:s.edges.union(arcs), withdrawal:if (drop) k else s.withdrawal,
      prior:if (drop) a.past else s.prior,
      retired:if (drop) a.holder else s.retired, refused:refused,
      unsafeJoin:s.unsafeJoin or (sync and separated and allowed),
      missed:s.missed or (refused and not(separated)) }
  }
  // Cases 0..4 exercise the named positive paths. Case 5 ranges over all
  // six directions four times after a shared partner and chain. Cases 6..7
  // withdraw then sync or pick through the partner. Cases 8..10 keep the
  // old holder against withdrawal, then try a direct sync, a shared partner
  // on both sides, or a partner that has itself merged the kept holder.
  pure def command(c:int, n:int, anyJoin:str): str =
    if (n == 0) "dev" else if (n == 1) "main"
    else if (c >= 6) {
      if (n == 2) "fork" else if (n == 3) "withdraw"
      else if (c >= 8) {
        if (n == 4) "merge_conflict_keep" else if (n == 5) "main"
        else if (c == 10) (if (n == 6) "devThird" else "sync")
        else if (c == 8 or n >= 8) "syncThird"
        else if (n == 6) "merge_accept" else "through"
      }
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
  action init = all { s' = initial, nondet c = 0.to(10).oneOf()
    path' = c }
  action step = {
    nondet d = Set("sync","back","through","syncThird","devThird","thirdMain").oneOf()
    all { path' = path, s' = if (s.n < 10) evolve(s, command(path,s.n,d)) else s }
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
  val witnessKeptPartner = path == 9 and s.n == 9 and s.refused and not(s.missed)
  val witnessInheritedWithdrawal = path == 10 and s.n == 8 and s.refused and not(s.missed)
  val witnessKeep = path == 8 and s.n == 7 and s.refused
}
module Correspondence { import ImportCorrespondence(defect = "").* }
module DropBasePreservationMutant { import ImportCorrespondence(defect = "base").* }
module FreshBridgeOnlyMutant { import ImportCorrespondence(defect = "first").* }
module DropEmptyBasePriorCheckMutant { import ImportCorrespondence(defect = "empty").* }
module DropAcceptedEmptyBaseCheckMutant { import ImportCorrespondence(defect = "accepted").* }
module EndpointOnlyEmptyBaseCheckMutant { import ImportCorrespondence(defect = "endpoints").* }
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
