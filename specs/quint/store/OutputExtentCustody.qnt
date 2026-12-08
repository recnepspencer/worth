// proof-mirror: workspaces/worth-query/crates/worth-query-host/src/application_home/journal_owners/query_obligations/output_blobs.rs:126-162 sha256:1af069efba6109287e4ddc3445c09a456009705e9903e49dcb8d5e0d3395f46d
// proof-mirror: workspaces/worth-query/crates/worth-query-execution-lineage/src/domain_computation/primary_graph/query_obligations/history/accepted_output.rs:212-230 sha256:e16c7944d3c810f5b466094129465bb4b671bcea9610cc45be95e34173d79261
// proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/record_serving/publication/director/arena_compaction/arena_evacuation.rs:113-154 sha256:75ad55c4db9a0dc4d2036b8228cf5466d5f60966c36298ff9dca1818053a6754
// proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/blob/catalog/named_commit.rs:109-130 sha256:fcae6b4b37b3b203c7a250c72dbe6fb5ad1e4940de72cb3794286fb9e2010d7c
// proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/blob/catalog/named_directory/reclaim.rs:25-55 sha256:1b1292a2eb39ff774e7ef4faddef3afcf0c22cccfea483313dc453be123b1427
// proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/blob/catalog/named_directory/reclaim.rs:103-171 sha256:e64ebf16250e1ac8d071ff276353dd7f8b331fb30c2390308588df284c3d7ef2
// proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/blob/catalog/named_directory/reclaim.rs:179-195 sha256:891b0be965f8bf08db77333e6c7910b6d92c9d5b75a11f6d95d05e1dd8e37a21
// Anchor membership precedes an obligation reference. Only a complete fold
// authorizes its removal. A bounded Home reclaim pass can release the output
// chunks once they have no selected object or reader hold.
// Extent compaction moves the selected bytes before
// old ranges become reclaimable, and checkpoint coverage protects old reads.
module OutputExtentCustody {
  const KEEP_REFERENCED: bool

  pure val Blobs = Set(1, 2)
  type StoreState = {
    anchored: Set[int],
    chunks: Set[int],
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
    anchored: Set(), chunks: Set(), prepared: Set(), accepted: Set(), pinned: false, covered: false,
    selected: 1, copying: false, retired: Set(), reclaimed: Set(), reclaimCount: 0, open: true
  }

  action anchor(blob: int): bool = all {
    state.open, not(state.anchored.contains(blob)),
    state' = state.with("anchored", state.anchored.union(Set(blob)))
      .with("chunks", state.chunks.union(Set(blob)))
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

  action releaseOutputChunk(blob: int): bool = all {
    state.open, not(state.pinned), state.chunks.contains(blob),
    not(state.anchored.contains(blob)),
    state' = state.with("chunks", state.chunks.exclude(Set(blob)))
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
    any { anchor(blob), prepare(blob), accept(blob), discharge(blob), collect(blob), releaseOutputChunk(blob) },
  }

  val NoLiveBlobReclaimed = and {
    state.prepared.union(state.accepted).subseteq(state.anchored),
    state.anchored.subseteq(state.chunks),
  }
  val ReclaimAtMostOnce = state.reclaimCount == state.reclaimed.size()
  val NoLiveExtentReclaimed =
    not(state.reclaimed.contains(state.selected)) and (state.pinned implies not(state.reclaimed.contains(1)))
  val Safety = and { NoLiveBlobReclaimed, ReclaimAtMostOnce, NoLiveExtentReclaimed }

  pure def wellFormed(s: StoreState): bool = and {
    s.prepared.union(s.accepted).subseteq(s.anchored),
    s.anchored.subseteq(s.chunks),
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
    nondet chunks = Blobs.powerset().oneOf()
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
      anchored: anchored, chunks: chunks, prepared: prepared, accepted: accepted,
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
