// proof-mirror: workspaces/worth-store/crates/worth-store-application/src/query_obligations/output_blobs.rs:144-167 sha256:fc28c4f366eed3d1d0f5d6eb99ff717a30ff8d3bf0b3d8fab3b6b64bd2acfc4a
// proof-mirror: workspaces/worth-query/crates/worth-query-execution-lineage/src/domain_computation/primary_graph/query_obligations/history/accepted_output.rs:225-243 sha256:e16c7944d3c810f5b466094129465bb4b671bcea9610cc45be95e34173d79261
// proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/anchored_records/publication/wal_bytes.rs:1-102 sha256:74820a8fa17459ae51a04fa63939cb3e516f9f29c4ae1d9464201a2df6aa3eef
// proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/record_serving/publication/director/arena_evacuation.rs:114-154 sha256:764083e56e7daa755471f9b771d95f99d9b01aa665470521ac98a4d822241490
// Anchor membership precedes an obligation reference. Only a complete fold
// authorizes its removal. Extent compaction moves the selected bytes before
// old ranges become reclaimable, and checkpoint coverage protects old reads.
module OutputExtentCustody {
  const KEEP_REFERENCED: bool

  pure val Blobs = Set(1, 2)
  type StoreState = {
    anchored: Set[int],
    prepared: Set[int],
    accepted: Set[int],
    pinned: bool,
    covered: bool,
    selected: int,
    copying: bool,
    retired: Set[int],
    reclaimed: Set[int],
    reclaimCount: int,
    open: bool,
  }

  var state: StoreState

  action init = state' = {
    anchored: Set(), prepared: Set(), accepted: Set(), pinned: false, covered: false,
    selected: 1, copying: false, retired: Set(), reclaimed: Set(), reclaimCount: 0, open: true
  }

  action anchor(blob: int): bool = all {
    state.open, not(state.anchored.contains(blob)),
    state' = state.with("anchored", state.anchored.union(Set(blob)))
  }

  action prepare(blob: int): bool = all {
    state.open, state.anchored.contains(blob),
    state' = state.with("prepared", state.prepared.union(Set(blob)))
  }

  action accept(blob: int): bool = all {
    state.open, state.prepared.contains(blob),
    state' = state.with("prepared", state.prepared.exclude(Set(blob))).with("accepted", Set(blob))
  }

  action discharge(blob: int): bool = all {
    state.open, state.prepared.contains(blob),
    state' = state.with("prepared", state.prepared.exclude(Set(blob)))
  }

  action collect(blob: int): bool = all {
    state.open, state.anchored.contains(blob),
    not(KEEP_REFERENCED) or not(state.prepared.union(state.accepted).contains(blob)),
    state' = state.with("anchored", state.anchored.exclude(Set(blob)))
  }

  action copy = all {
    state.open, state.selected == 1, not(state.copying),
    state' = state.with("copying", true)
  }

  action adopt = all {
    state.open, state.copying,
    state' = state.with("selected", 2).with("copying", false).with("retired", Set(1))
  }

  action pin = all {
    state.open, state.selected == 1, not(state.pinned),
    state' = state.with("pinned", true)
  }

  action unpin = all { state.pinned, state' = state.with("pinned", false) }

  action checkpoint = all {
    state.open, state.selected == 2, not(state.covered),
    state' = state.with("covered", true)
  }

  action reclaim = all {
    state.open, state.covered, not(state.pinned), state.retired.contains(1),
    state' = state.with("retired", Set()).with("reclaimed", Set(1))
      .with("reclaimCount", state.reclaimCount + 1)
  }

  action crash = all {
    state.open,
    state' = state.with("open", false).with("pinned", false).with("copying", false)
  }

  action reopen = all {
    not(state.open),
    state' = state.with("open", true)
  }

  action idle = state' = state

  action step = any {
    copy, adopt, pin, unpin, checkpoint, reclaim, crash, reopen,
    nondet blob = Blobs.oneOf()
    any { anchor(blob), prepare(blob), accept(blob), discharge(blob), collect(blob) },
  }

  val NoLiveBlobReclaimed = state.prepared.union(state.accepted).subseteq(state.anchored)
  val ReclaimAtMostOnce = state.reclaimCount == state.reclaimed.size()
  val NoLiveExtentReclaimed =
    not(state.reclaimed.contains(state.selected)) and (state.pinned implies not(state.reclaimed.contains(1)))
  val Safety = and { NoLiveBlobReclaimed, ReclaimAtMostOnce, NoLiveExtentReclaimed }

  pure def wellFormed(s: StoreState): bool = and {
    s.prepared.union(s.accepted).subseteq(s.anchored),
    s.reclaimCount == s.reclaimed.size(),
    not(s.reclaimed.contains(s.selected)),
    s.pinned implies not(s.reclaimed.contains(1)),
    Set(1, 2).contains(s.selected),
    s.retired.subseteq(Set(1)),
    s.reclaimed.subseteq(Set(1)),
    s.retired.intersect(s.reclaimed).size() == 0,
    s.selected == 1 implies and { not(s.covered), s.retired.size() == 0 },
    s.copying implies (s.selected == 1 and s.open),
  }

  val Inductive = wellFormed(state)

  // A one-step verification from any well-formed state proves preservation
  // independently of the bounded reachability search from init.
  action anyWellFormed = {
    nondet anchored = Blobs.powerset().oneOf()
    nondet prepared = Blobs.powerset().oneOf()
    nondet accepted = Blobs.powerset().oneOf()
    nondet pinned = Set(false, true).oneOf()
    nondet covered = Set(false, true).oneOf()
    nondet selected = Blobs.oneOf()
    nondet copying = Set(false, true).oneOf()
    nondet retired = Set(1).powerset().oneOf()
    nondet reclaimed = Set(1).powerset().oneOf()
    nondet open = Set(false, true).oneOf()
    val candidate = {
      anchored: anchored, prepared: prepared, accepted: accepted,
      pinned: pinned, covered: covered, selected: selected, copying: copying,
      retired: retired, reclaimed: reclaimed, reclaimCount: reclaimed.size(), open: open,
    }
    all { wellFormed(candidate), state' = candidate }
  }

}

module VerifyOutputExtentCustody {
  import OutputExtentCustody(KEEP_REFERENCED = true).* from "./OutputExtentCustody"
}

module ReclaimsReferencedOutput {
  import OutputExtentCustody(KEEP_REFERENCED = false).* from "./OutputExtentCustody"
}
