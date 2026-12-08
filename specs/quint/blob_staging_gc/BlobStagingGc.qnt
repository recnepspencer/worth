// proof-mirror: crates/worth-runtime-world/src/global_relational/blobs/promotion.rs:32-64 sha256:11f8603215ff408a394f9f0279ed8ed7f6f50b674112b19fc4192135e0d0c9e3
// proof-mirror: crates/worth-runtime-world/src/lifecycle/owner/execution_service/occurrence_follower.rs:173-187 sha256:55ccbd927f5a1a8e1059a98fb8ce8ffb50f759408f02043b10480e48f9cb6640
// proof-mirror: crates/worth-runtime-world/src/global_relational/blobs/reachability.rs:43-76 sha256:022fbe1e44c17bb3f34b71f32d1e338ea7e86f2bb0208154fde535169a730bbd
// proof-mirror: crates/worth-runtime-world/src/global_relational/blobs/expiry.rs:24-108 sha256:ce31549492a4be921beca84787ed2624c9c944cb92ca3dc42477118a3e65a894
// proof-mirror: workspaces/worth-query/crates/worth-query-execution-attempt/src/domain_computation/primary_graph/provider/application_attempt_state/commit_preparation/relational_commit/commit_execution/durable/progression/native_completion.rs:23-37 sha256:393b2f985d6cf6a425d1be9f939706387f99441a9edb28dea804ae91ae24121f
// A finite model of one blob field on each of two branches. The custody
// ledger counts branch holders while snapshots and readers hold independent
// protection. An attachment changes the field and retires its staging lease
// as one transition.
module BlobStagingGc {
  const DROP_READER_PROTECTION: bool
  const KEEP_ATTACHED_LEASE: bool

  type Lease = { blob: int, principal: int, expires: int }
  type State = {
    tick: int,
    present: Set[int],
    staged: Set[Lease],
    committed: Set[int],
    branches: Set[int],
    selected: int -> int,
    refs: int -> int,
    snapshots: Set[int],
    readers: Set[int],
  }

  val blobs = Set(1, 2)
  val people = Set(1, 2)
  val noBlob = 0
  var s: State

  action init = s' = {
    tick: 0,
    present: Set(),
    staged: Set(),
    committed: Set(),
    branches: Set(1),
    selected: Map(1 -> noBlob, 2 -> noBlob),
    refs: Map(noBlob -> 0, 1 -> 0, 2 -> 0),
    snapshots: Set(),
    readers: Set(),
  }

  pure def adjust(refs: int -> int, blob: int, delta: int): int -> int =
    if (blob == noBlob) refs else refs.put(blob, refs.get(blob) + delta)

  action stage(blob, principal) = all {
    not(s.present.contains(blob)),
    not(s.committed.contains(blob)),
    s' = {
      ...s,
      present: s.present.union(Set(blob)),
      staged: s.staged.union(Set({ blob: blob, principal: principal, expires: s.tick + 2 })),
    },
  }

  action attach(branch, blob, actor, allowed) = all {
    s.branches.contains(branch),
    val matches = s.staged.filter(lease => lease.blob == blob
      and lease.principal == actor and s.tick < lease.expires)
    if (allowed and matches.size() == 1) {
      val away = adjust(s.refs, s.selected.get(branch), -1)
      s' = {
        ...s,
        staged: if (KEEP_ATTACHED_LEASE) s.staged else s.staged.exclude(matches),
        committed: s.committed.union(Set(blob)),
        selected: s.selected.put(branch, blob),
        refs: adjust(away, blob, 1),
      }
    } else s' = s,
  }

  action fork = all {
    s.branches.contains(1),
    not(s.branches.contains(2)),
    val inherited = s.selected.get(1)
    s' = {
      ...s,
      branches: s.branches.union(Set(2)),
      selected: s.selected.put(2, inherited),
      refs: adjust(s.refs, inherited, 1),
    },
  }

  action retire(branch) = all {
    s.branches.contains(branch),
    s' = {
      ...s,
      branches: s.branches.exclude(Set(branch)),
      selected: s.selected.put(branch, noBlob),
      refs: adjust(s.refs, s.selected.get(branch), -1),
    },
  }

  action pin(blob) = all {
    s.refs.get(blob) > 0,
    s' = { ...s, snapshots: s.snapshots.union(Set(blob)) },
  }

  action openReader(blob) = all {
    s.refs.get(blob) > 0 or s.snapshots.contains(blob),
    s' = { ...s, readers: s.readers.union(Set(blob)) },
  }

  action reclaim(blob) = all {
    s.present.contains(blob),
    s.refs.get(blob) == 0,
    not(s.snapshots.contains(blob)),
    DROP_READER_PROTECTION or not(s.readers.contains(blob)),
    not(s.staged.exists(lease => lease.blob == blob and s.tick < lease.expires)),
    s' = {
      ...s,
      present: s.present.exclude(Set(blob)),
      staged: s.staged.filter(lease => lease.blob != blob),
    },
  }

  action abortStaged(blob, principal) = all {
    s.staged.exists(lease => lease.blob == blob and lease.principal == principal),
    s' = {
      ...s,
      present: s.present.exclude(Set(blob)),
      staged: s.staged.filter(lease => lease.blob != blob),
    },
  }

  action step = {
    nondet blob = blobs.oneOf()
    nondet principal = people.oneOf()
    nondet branch = Set(1, 2).oneOf()
    nondet allowed = Set(true, false).oneOf()
    any {
      stage(blob, principal),
      attach(branch, blob, principal, allowed),
      fork,
      retire(branch),
      pin(blob),
      openReader(blob),
      s' = { ...s, readers: s.readers.exclude(Set(blob)) },
      s' = { ...s, snapshots: s.snapshots.exclude(Set(blob)) },
      all { s.tick < 3, s' = { ...s, tick: s.tick + 1 } },
      reclaim(blob),
      abortStaged(blob, principal),
    }
  }

  val ExactRefs = blobs.forall(blob =>
    s.refs.get(blob) == s.branches.filter(branch => s.selected.get(branch) == blob).size())

  val StageIsolation = s.staged.forall(lease =>
    not(s.committed.contains(lease.blob)) and s.refs.get(lease.blob) == 0
    and s.present.contains(lease.blob))

  val LiveMedia = blobs.forall(blob =>
    (s.refs.get(blob) > 0 or s.snapshots.contains(blob) or s.readers.contains(blob))
    implies (s.present.contains(blob) and s.committed.contains(blob)))

  val Safety = ExactRefs and StageIsolation and LiveMedia
}

module BlobStagingGcChecked {
  import BlobStagingGc(DROP_READER_PROTECTION = false, KEEP_ATTACHED_LEASE = false).*
}

module ReclaimsLiveReader {
  import BlobStagingGc(DROP_READER_PROTECTION = true, KEEP_ATTACHED_LEASE = false).*
}

module KeepsAttachedLease {
  import BlobStagingGc(DROP_READER_PROTECTION = false, KEEP_ATTACHED_LEASE = true).*
}
