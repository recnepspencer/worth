// proof-mirror: crates/worth-runtime-world/src/lifecycle/owner/execution_service.rs:337-351 sha256:4adf9583f52b8a5bf8fb2bffeb120d21be440581420b4f10c593b8627f8404fd
// proof-mirror: crates/worth-runtime-world/src/global_relational/blobs/promotion.rs:33-75 sha256:cf7ab4940810d2b7190651b3ac3b00826b5fdd0ad806c2ba6bf410a2f0b3ad6e
// proof-mirror: crates/worth-runtime-world/src/global_relational/blobs/promotion.rs:125-168 sha256:df22988d71e4b6fd43868311121123368300615187db5f1ce7b936781701490f
// proof-mirror: crates/worth-runtime-world/src/global_relational/blobs/attempt.rs:75-107 sha256:ca8112bf353bea960367b66f4720434c0ac6efae549aebf30f479ade8842e9b2
// proof-mirror: crates/worth-runtime-world/src/global_relational/blobs/attempt.rs:138-153 sha256:9163609ca0b5efd1412c7c02143b3f444c06e18824bc13036c7d6f4eac667eaa
// proof-mirror: crates/worth-runtime-world/src/global_relational/blobs/reachability.rs:110-147 sha256:f70d978c7bc5f0bc183247d73d3a4a73f813a561d3b1a92d6366de090549a0ca
// proof-mirror: workspaces/worth-query/crates/worth-query-host/src/application_home/blob_authoring.rs:138-152 sha256:eadeb174ac3aad3c93d7abeecb4fbff3651792777dc7a172c8157ffe7e97fec4
// proof-mirror: crates/worth-runtime-world/src/lifecycle/owner/execution_service/occurrence_follower.rs:174-188 sha256:55ccbd927f5a1a8e1059a98fb8ce8ffb50f759408f02043b10480e48f9cb6640
// proof-mirror: crates/worth-runtime-world/src/global_relational/blobs/reachability.rs:43-76 sha256:022fbe1e44c17bb3f34b71f32d1e338ea7e86f2bb0208154fde535169a730bbd
// proof-mirror: crates/worth-runtime-world/src/global_relational/blobs/expiry.rs:24-108 sha256:7e32e6f53736408f75858d35a809f8f33a9c6a705b3ba56ed2eb0e7bd55472a9
// proof-mirror: workspaces/worth-query/crates/worth-query-execution-attempt/src/domain_computation/primary_graph/provider/application_attempt_state/commit_preparation/relational_commit/commit_execution/durable/progression/native_completion.rs:23-41 sha256:d9038f874f85f59b8b54a292a9b03c5462fd3298a3298dc3bf8342f619a0959e
// A finite model of one blob field on each of two branches. The custody
// ledger counts branch holders while snapshots and readers hold independent
// protection. An attachment changes the field and retires its staging lease
// as one transition.
module BlobStagingGc {
  const DROP_READER_PROTECTION: bool
  const KEEP_ATTACHED_LEASE: bool
  const ABORT_SHARED_OBJECT: bool

  type Lease = { id: int, blob: int, principal: int, expires: int }
  type State = {
    tick: int,
    present: Set[int],
    staged: Set[Lease],
    committed: Set[int],
    settled: Set[int],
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
    settled: Set(),
    branches: Set(1),
    selected: Map(1 -> noBlob, 2 -> noBlob),
    refs: Map(noBlob -> 0, 1 -> 0, 2 -> 0),
    snapshots: Set(),
    readers: Set(),
  }

  pure def adjust(refs: int -> int, blob: int, delta: int): int -> int =
    if (blob == noBlob) refs else refs.put(blob, refs.get(blob) + delta)

  action stage(id, blob, principal) = all {
    not(s.staged.exists(lease => lease.id == id)),
    s' = {
      ...s,
      present: s.present.union(Set(blob)),
      staged: s.staged.union(Set({ id: id, blob: blob, principal: principal, expires: s.tick + 2 })),
      settled: s.settled.exclude(Set(id)),
    },
  }

  action attach(branch, id, actor, allowed) = all {
    s.branches.contains(branch),
    val matches = s.staged.filter(lease => lease.id == id
      and lease.principal == actor and s.tick < lease.expires)
    if (allowed and matches.size() == 1) {
      val blob = matches.fold(0, (_, lease) => lease.blob)
      val away = adjust(s.refs, s.selected.get(branch), -1)
      s' = {
        ...s,
        staged: if (KEEP_ATTACHED_LEASE) s.staged else s.staged.exclude(matches),
        settled: s.settled.union(Set(id)),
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
      committed: s.committed.exclude(Set(blob)),
    },
  }

  action abortStaged(id, principal) = all {
    val matches = s.staged.filter(lease => lease.id == id and lease.principal == principal)
    all {
      matches.size() == 1,
      s' = {
        ...s,
        present: if (ABORT_SHARED_OBJECT) s.present.exclude(matches.map(lease => lease.blob)) else s.present,
        staged: s.staged.exclude(matches),
      },
    }

  }

  action reopen = s' = { ...s, staged: Set(), snapshots: Set(), readers: Set() }

  action step = {
    nondet blob = blobs.oneOf()
    nondet id = Set(1, 2).oneOf()
    nondet principal = people.oneOf()
    nondet branch = Set(1, 2).oneOf()
    nondet allowed = Set(true, false).oneOf()
    any {
      stage(id, blob, principal),
      attach(branch, id, principal, allowed),
      fork,
      retire(branch),
      pin(blob),
      openReader(blob),
      s' = { ...s, readers: s.readers.exclude(Set(blob)) },
      s' = { ...s, snapshots: s.snapshots.exclude(Set(blob)) },
      all { s.tick < 3, s' = { ...s, tick: s.tick + 1 } },
      reclaim(blob),
      abortStaged(id, principal),
      reopen,
    }
  }

  val ExactRefs = blobs.forall(blob =>
    s.refs.get(blob) == s.branches.filter(branch => s.selected.get(branch) == blob).size())

  val StageIsolation = s.staged.forall(lease =>
    not(s.settled.contains(lease.id)) and s.present.contains(lease.blob))
    and s.staged.map(lease => lease.id).size() == s.staged.size()

  val LiveMedia = blobs.forall(blob =>
    (s.refs.get(blob) > 0 or s.snapshots.contains(blob) or s.readers.contains(blob))
    implies (s.present.contains(blob) and s.committed.contains(blob)))

  val Safety = ExactRefs and StageIsolation and LiveMedia
}

module BlobStagingGcChecked {
  import BlobStagingGc(DROP_READER_PROTECTION = false, KEEP_ATTACHED_LEASE = false, ABORT_SHARED_OBJECT = false).*
}

module ReclaimsLiveReader {
  import BlobStagingGc(DROP_READER_PROTECTION = true, KEEP_ATTACHED_LEASE = false, ABORT_SHARED_OBJECT = false).*
}

module KeepsAttachedLease {
  import BlobStagingGc(DROP_READER_PROTECTION = false, KEEP_ATTACHED_LEASE = true, ABORT_SHARED_OBJECT = false).*
}

module DeletesSharedObjectOnAbort {
  import BlobStagingGc(DROP_READER_PROTECTION = false, KEEP_ATTACHED_LEASE = false, ABORT_SHARED_OBJECT = true).*
}
