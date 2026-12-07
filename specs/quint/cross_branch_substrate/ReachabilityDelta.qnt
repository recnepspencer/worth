// proof-mirror: crates/worth-global-substrate/src/reachability.rs:64-70 sha256:204e1c0a35eedae343750b0fc2a274aadf2f8028c9b7876350beecd251d784ee
// proof-mirror: crates/worth-global-substrate/src/reachability.rs:106-136 sha256:6c6ce0998d784623b7904d456c4b76a68e2961133a885d072207dfdcf47abe83
// proof-mirror: crates/worth-global-substrate/src/head_moves_contributions.rs:41-53 sha256:ee17d7dfc00b3a84a55a76256db9923a1854e606790e1fe437ac661f02d26f80
module ReachabilityDelta {
  const REMOVE_FIRST: bool
  const SKIP_REMOVAL: bool
  type Counts = {
    branches: Set[int],
    count: int,
    dipped: bool,
    reclaimed: bool,
    before: int,
  }
  var counts: Counts

  action init = counts' = {
    branches: Set(0), count: 1, dipped: false, reclaimed: false, before: 0,
  }

  action update(add: Set[int], remove: Set[int]): bool = {
    val afterAdd = counts.count + add.size()
    val afterRemove = afterAdd - (if (SKIP_REMOVAL) 0 else remove.size())
    all {
      add.intersect(counts.branches).size() == 0,
      remove.subseteq(counts.branches),
      counts' = {
        branches: counts.branches.union(add).exclude(remove),
        count: afterRemove,
        dipped: REMOVE_FIRST and counts.count > 0 and afterRemove > 0
          and counts.count - remove.size() == 0,
        reclaimed: counts.count > 0 and afterRemove == 0,
        before: counts.count,
      },
    }
  }

  action step = {
    nondet add = Set(Set(), Set(0), Set(1)).oneOf()
    nondet remove = Set(Set(), Set(0), Set(1)).oneOf()
    update(add, remove)
  }

  val IncrementalEqualsFullRebuild = counts.count == counts.branches.size()
  val ZeroDipPromotionCustody = not(counts.dipped)
  val NoPrematureReclamation = counts.reclaimed == (counts.before > 0 and counts.branches.size() == 0)
  val ReachabilitySafety = all {
    IncrementalEqualsFullRebuild,
    ZeroDipPromotionCustody,
    NoPrematureReclamation,
  }
}

module CheckedReachabilityDelta {
  import ReachabilityDelta(REMOVE_FIRST = false, SKIP_REMOVAL = false).*
}

module RetiresBeforeTransfer {
  import ReachabilityDelta(REMOVE_FIRST = true, SKIP_REMOVAL = false).*
}

module KeepsRetiredCount {
  import ReachabilityDelta(REMOVE_FIRST = false, SKIP_REMOVAL = true).*
}
