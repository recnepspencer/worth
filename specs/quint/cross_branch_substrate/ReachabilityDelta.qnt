// proof-mirror: crates/worth-global-substrate/src/reachability.rs:62-80 sha256:da5020fc6d9bd753735f207ff5e9341b0ab9fc833512d40a97599478eaa2aca6
// proof-mirror: crates/worth-global-substrate/src/reachability.rs:123-156 sha256:af1cfa28234c36817477317ac112e0dd2c3ff1ddfe37618ecbbbd31d77283a32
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
