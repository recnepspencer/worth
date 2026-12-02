// -*- mode: Bluespec; -*-
/**
 * One ProductRef: its live head, its durable head, and the gesture fork it
 * integrates by compare-and-swap.
 *
 * A Quint port of specs/tla/host_custody/ProductRefDurability.tla, whose `head`
 * is `live` here (`head` is a Quint built-in). Versions are a bounded logical
 * publication order. A gesture forks the head it expects, stages the fork as the
 * live head, and the flush acknowledges it and makes the replaced head eligible
 * for retirement. A restart before the flush discards the staged head and the
 * fork's live permit. `RefuseStale` is the compare-and-swap refusal a stale
 * gesture takes.
 */
module ProductRefDurability {
  const MAX_REVISION: int
  pure val NONE = -1

  var live: int
  var durable: int
  var expected: int
  var fork: int
  var acked: int
  var replaced: Set[int]
  var closes: int -> int

  val Integrating: bool = live != durable

  action init = all {
    live' = 0,
    durable' = 0,
    expected' = NONE,
    fork' = NONE,
    acked' = 0,
    replaced' = Set(),
    closes' = 0.to(MAX_REVISION).mapBy(_ => 0),
  }

  action unchanged = all {
    live' = live, durable' = durable, expected' = expected, fork' = fork,
    acked' = acked, replaced' = replaced, closes' = closes,
  }

  action Fork: bool = all {
    not(Integrating),
    fork == NONE,
    live < MAX_REVISION,
    expected' = live,
    fork' = live + 1,
    live' = live, durable' = durable, acked' = acked, replaced' = replaced, closes' = closes,
  }

  action Advance: bool = all {
    not(Integrating),
    live < MAX_REVISION,
    live' = live + 1,
    durable' = live + 1,
    expected' = expected, fork' = fork, acked' = acked, replaced' = replaced, closes' = closes,
  }

  action RefuseStale: bool = all {
    not(Integrating),
    fork != NONE,
    expected != live,
    unchanged,
  }

  action StageIntegrate: bool = all {
    not(Integrating),
    fork != NONE,
    expected == live,
    live' = fork,
    durable' = durable, expected' = expected, fork' = fork, acked' = acked,
    replaced' = replaced, closes' = closes,
  }

  action FlushIntegrate: bool = all {
    Integrating,
    durable' = live,
    acked' = live,
    replaced' = replaced.union(Set(durable)),
    expected' = NONE,
    fork' = NONE,
    live' = live, closes' = closes,
  }

  action Discard: bool = all {
    not(Integrating),
    fork != NONE,
    expected' = NONE,
    fork' = NONE,
    live' = live, durable' = durable, acked' = acked, replaced' = replaced, closes' = closes,
  }

  action CloseBranch(branch: int): bool = all {
    replaced.contains(branch),
    closes.get(branch) == 0,
    closes' = closes.set(branch, closes.get(branch) + 1),
    live' = live, durable' = durable, expected' = expected, fork' = fork,
    acked' = acked, replaced' = replaced,
  }

  action Restart: bool = all {
    live' = durable,
    expected' = NONE,
    fork' = NONE,
    durable' = durable, acked' = acked, replaced' = replaced, closes' = closes,
  }

  action step = any {
    Fork, Advance, RefuseStale, Discard, Restart, StageIntegrate, FlushIntegrate,
    { nondet branch = 0.to(MAX_REVISION).oneOf() CloseBranch(branch) },
  }

  // Invariants of the TLA+ model --------------------------------------------

  val TypeOK: bool = and {
    live >= 0, live <= MAX_REVISION, durable >= 0, durable <= MAX_REVISION,
    acked >= 0, acked <= MAX_REVISION,
    (expected == NONE) == (fork == NONE),
    if (Integrating) and { expected == durable, fork == live, live == durable + 1 }
    else expected == NONE or fork == expected + 1,
  }

  val AckedIntegrateSurvivesCrash: bool = live >= acked and durable >= acked

  val BranchRetirementAtMostOnce: bool = closes.keys().forall(r => closes.get(r) <= 1)

  val inv: bool = and { TypeOK, AckedIntegrateSurvivesCrash, BranchRetirementAtMostOnce }
}

module ProductRefDurabilityChecked {
  import ProductRefDurability(MAX_REVISION = 4).*
}
