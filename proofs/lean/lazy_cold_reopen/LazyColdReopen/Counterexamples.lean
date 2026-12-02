import LazyColdReopen.Runtime

/-!
# Negative Counterexample Witness Theorems (Issue #692)

Proves that removing ANY single safety guard in lazy cold-paged reopen breaks
equivalence, fail-closed integrity, or bounded residency:
  1. `counterexample_skip_wal_replay_breaks_equivalence`
  2. `counterexample_skip_root_check_breaks_fail_closed`
  3. `counterexample_accept_corrupt_wal_middle_breaks_fail_closed`
  4. `counterexample_apply_torn_terminal_frame_breaks_equivalence`
  5. `counterexample_refuse_torn_terminal_tail_drops_valid_prefix`
  6. `counterexample_drop_tombstone_resurrects_row`
  7. `counterexample_evict_dirty_hot_breaks_equivalence`
  8. `counterexample_unversioned_cache_key_serves_stale_after_publish`
  9. `counterexample_unbounded_cache_exceeds_cap`
-/
namespace LazyColdReopen

/-- Sample disk with cold page `1 -> 10` and uncovered WAL put `1 -> 99`. -/
def sampleWalDisk : DiskHome := {
  rootEpoch := 1
  coveredWalLsn := 0
  nextEpochAlloc := 2
  nextWalLsn := 2
  rootCorrupt := false
  coldRoots := [(1, [{ pageId := 1, val := 10, corrupt := false }])]
  staged := none
  branchCount := 1
  checkpointHistory := []
  walTail := [{ lsn := 1, key := 1, op := .put 99, status := .clean }]
}

/-- Sample disk with corrupted checkpoint root. -/
def sampleCorruptRootDisk : DiskHome := {
  sampleWalDisk with rootCorrupt := true
}

/-- Sample disk with a corrupted middle WAL frame (followed by a clean frame). -/
def sampleCorruptWalMiddleDisk : DiskHome := {
  sampleWalDisk with
  nextWalLsn := 3
  walTail := [
    { lsn := 1, key := 1, op := .put 50, status := .corrupt },
    { lsn := 2, key := 1, op := .put 99, status := .clean }
  ]
}

/-- Sample disk with a clean prefix plus an uncommitted terminal `.torn` frame. -/
def sampleTornTerminalDisk : DiskHome := {
  sampleWalDisk with
  nextWalLsn := 3
  walTail := [
    { lsn := 1, key := 1, op := .put 50, status := .clean },
    { lsn := 2, key := 1, op := .put 999, status := .torn }
  ]
}

/-- Sample disk with cold page `1 -> 10` deleted by an uncovered WAL tombstone. -/
def sampleTombstoneDisk : DiskHome := {
  sampleWalDisk with
  walTail := [{ lsn := 1, key := 1, op := .del, status := .clean }]
}

/-- Mutant 1: skips WAL replay on open. -/
def lazyOpenSkipWal (cap : Nat) (disk : DiskHome) : OpenResult LazyRuntime :=
  if disk.rootCorrupt then .corruptRoot
  else
    .ok {
      cap := cap, disk := { disk with staged := none },
      boundRootEpoch := disk.rootEpoch, resident := [], hotOverlay := [],
      openColdFaults := 0
    }

/-- Mutant 2: skips checkpoint root integrity verification on open. -/
def lazyOpenSkipRootCheck (cap : Nat) (disk : DiskHome) : OpenResult LazyRuntime :=
  match sanitizeWal disk.walTail with
  | none => .corruptWal
  | some validWal =>
    let cleanDisk := { disk with walTail := validWal, staged := none }
    .ok {
      cap := cap, disk := cleanDisk, boundRootEpoch := cleanDisk.rootEpoch,
      resident := [], hotOverlay := replayWal cleanDisk.coveredWalLsn validWal,
      openColdFaults := 0
    }

/-- Mutant 3: accepts middle WAL corruption instead of failing closed. -/
def lazyOpenAcceptCorruptMiddle (cap : Nat) (disk : DiskHome) : OpenResult LazyRuntime :=
  if disk.rootCorrupt then .corruptRoot
  else
    let cleanDisk := { disk with staged := none }
    .ok {
      cap := cap, disk := cleanDisk, boundRootEpoch := cleanDisk.rootEpoch,
      resident := [], hotOverlay := replayWal cleanDisk.coveredWalLsn cleanDisk.walTail,
      openColdFaults := 0
    }

/-- Mutant 4: replays a terminal `.torn` frame instead of truncating it. -/
def lazyOpenApplyTornTerminal (cap : Nat) (disk : DiskHome) : OpenResult LazyRuntime :=
  if disk.rootCorrupt then .corruptRoot
  else
    let cleanDisk := { disk with staged := none }
    .ok {
      cap := cap, disk := cleanDisk, boundRootEpoch := cleanDisk.rootEpoch,
      resident := [], hotOverlay := replayWal cleanDisk.coveredWalLsn cleanDisk.walTail,
      openColdFaults := 0
    }

/-- Mutant 5: refuses to open on a terminal `.torn` frame instead of truncating to valid prefix. -/
def lazyOpenRefuseTornTerminal (cap : Nat) (disk : DiskHome) : OpenResult LazyRuntime :=
  if disk.rootCorrupt then .corruptRoot
  else if allClean disk.walTail then
    let cleanDisk := { disk with staged := none }
    .ok {
      cap := cap, disk := cleanDisk, boundRootEpoch := cleanDisk.rootEpoch,
      resident := [], hotOverlay := replayWal cleanDisk.coveredWalLsn cleanDisk.walTail,
      openColdFaults := 0
    }
  else .corruptWal

/-- Mutant 6: ignores tombstones in `hotOverlay` and falls through to cold storage. -/
def lazyReadDropTombstone (rt : LazyRuntime) (k : Nat) : ReadResult :=
  match lookupAssoc rt.hotOverlay k with
  | some (some v) => .found v
  | _ => coldReadResult rt.disk.currentColdPages k

/-- Mutant 7: evicts dirty hot overlay entries under memory pressure. -/
def evictDirtyHotMutant (rt : LazyRuntime) : LazyRuntime :=
  { rt with hotOverlay := [] }

/-- Mutant 8: looks up resident cache by unversioned `pageId` (ignoring `rootEpoch`),
    serving stale pre-checkpoint bytes after `PublishRoot`. -/
def lazyReadUnversionedCache (rt : LazyRuntime) (k : Nat) : ReadResult :=
  match lookupAssoc rt.hotOverlay k with
  | some (some v) => .found v
  | some none => .missing
  | none =>
    match rt.resident.find? (fun e => e.key.pageId == k) with
    | some e => .found e.val
    | none => coldReadResult rt.disk.currentColdPages k

/-- Mutant 9: admits faulted cold pages without bounded LRU eviction. -/
def admitUnboundedMutant (rt : LazyRuntime) (k v : Nat) : LazyRuntime :=
  { rt with resident := { key := { rootEpoch := rt.boundRootEpoch, pageId := k }, val := v, pinned := false } :: rt.resident }

/-- Witness 1: skipping WAL tail replay serves stale `10` instead of committed `99`. -/
theorem counterexample_skip_wal_replay_breaks_equivalence :
    ∃ rt er,
      lazyOpenSkipWal 2 sampleWalDisk = .ok rt ∧
      eagerOpen sampleWalDisk = .ok er ∧
      (lazyRead rt 1).2 = .found 10 ∧
      eagerRead er 1 = .found 99 ∧
      (lazyRead rt 1).2 ≠ eagerRead er 1 := by
  refine ⟨_, _, rfl, rfl, rfl, rfl, by decide⟩

/-- Witness 2: skipping root check opens a corrupted Home that eager open refuses. -/
theorem counterexample_skip_root_check_breaks_fail_closed :
    (∃ rt, lazyOpenSkipRootCheck 2 sampleCorruptRootDisk = .ok rt) ∧
    eagerOpen sampleCorruptRootDisk = .corruptRoot := by
  exact ⟨⟨_, rfl⟩, rfl⟩

/-- Witness 3: accepting middle WAL corruption opens a Home that spec/eager open refuses. -/
theorem counterexample_accept_corrupt_wal_middle_breaks_fail_closed :
    (∃ rt, lazyOpenAcceptCorruptMiddle 2 sampleCorruptWalMiddleDisk = .ok rt) ∧
    lazyOpen 2 sampleCorruptWalMiddleDisk = .corruptWal ∧
    eagerOpen sampleCorruptWalMiddleDisk = .corruptWal := by
  exact ⟨⟨_, rfl⟩, rfl, rfl⟩

/-- Witness 4: applying a terminal torn frame serves uncommitted `999` instead of valid prefix `50`. -/
theorem counterexample_apply_torn_terminal_frame_breaks_equivalence :
    ∃ rtBad er,
      lazyOpenApplyTornTerminal 2 sampleTornTerminalDisk = .ok rtBad ∧
      eagerOpen sampleTornTerminalDisk = .ok er ∧
      (lazyRead rtBad 1).2 = .found 999 ∧
      eagerRead er 1 = .found 50 ∧
      (lazyRead rtBad 1).2 ≠ eagerRead er 1 := by
  refine ⟨_, _, rfl, rfl, rfl, rfl, by decide⟩

/-- Witness 5: refusing a terminal torn tail fails to recover a valid prefix that `lazyOpen` opens cleanly. -/
theorem counterexample_refuse_torn_terminal_tail_drops_valid_prefix :
    lazyOpenRefuseTornTerminal 2 sampleTornTerminalDisk = .corruptWal ∧
    (∃ rt, lazyOpen 2 sampleTornTerminalDisk = .ok rt ∧ (lazyRead rt 1).2 = .found 50) := by
  exact ⟨rfl, ⟨_, rfl, rfl⟩⟩

/-- Witness 6: dropping a hot tombstone resurrects deleted cold row `10` instead of `.missing`. -/
theorem counterexample_drop_tombstone_resurrects_row :
    ∃ rt er,
      lazyOpen 2 sampleTombstoneDisk = .ok rt ∧
      eagerOpen sampleTombstoneDisk = .ok er ∧
      lazyReadDropTombstone rt 1 = .found 10 ∧
      eagerRead er 1 = .missing ∧
      lazyReadDropTombstone rt 1 ≠ eagerRead er 1 := by
  refine ⟨_, _, rfl, rfl, rfl, rfl, by decide⟩

/-- Witness 7: evicting dirty hot overlay loses uncheckpointed write (`10 ≠ 99`). -/
theorem counterexample_evict_dirty_hot_breaks_equivalence :
    ∃ rt er,
      lazyOpen 2 sampleWalDisk = .ok rt ∧
      eagerOpen sampleWalDisk = .ok er ∧
      (lazyRead (evictDirtyHotMutant rt) 1).2 = .found 10 ∧
      eagerRead er 1 = .found 99 ∧
      (lazyRead (evictDirtyHotMutant rt) 1).2 ≠ eagerRead er 1 := by
  refine ⟨_, _, rfl, rfl, rfl, rfl, by decide⟩

/-- Witness 8: keying resident cache by `pageId` without `rootEpoch` serves stale `10`
    after `WriteColdPages -> PublishRoot` updates key `1` to `77`. -/
theorem counterexample_unversioned_cache_key_serves_stale_after_publish :
    let baseDisk : DiskHome := {
      rootEpoch := 1, coveredWalLsn := 0, nextEpochAlloc := 2, nextWalLsn := 1,
      rootCorrupt := false,
      coldRoots := [(1, [{ pageId := 1, val := 10, corrupt := false }])],
      staged := none, branchCount := 1, checkpointHistory := [], walTail := []
    }
    ∃ rt0 er0,
      lazyOpen 2 baseDisk = .ok rt0 ∧
      eagerOpen baseDisk = .ok er0 ∧
      let rt1 := (lazyRead rt0 1).1
      let rt2 := lazyPublishRoot (lazyWriteColdPages (lazyMutate rt1 1 (.put 77)))
      let er2 := eagerPublishRoot (eagerWriteColdPages (eagerMutate er0 1 (.put 77)))
      lazyReadUnversionedCache rt2 1 = .found 10 ∧
      (lazyRead rt2 1).2 = .found 77 ∧
      eagerRead er2 1 = .found 77 ∧
      lazyReadUnversionedCache rt2 1 ≠ eagerRead er2 1 := by
  refine ⟨_, _, rfl, rfl, rfl, rfl, rfl, by decide⟩

/-- Witness 9: admitting faulted cold pages without LRU eviction exceeds `cap` (`2 > 1`). -/
theorem counterexample_unbounded_cache_exceeds_cap :
    let baseDisk : DiskHome := {
      rootEpoch := 1, coveredWalLsn := 0, nextEpochAlloc := 2, nextWalLsn := 1,
      rootCorrupt := false,
      coldRoots := [(1, [{ pageId := 1, val := 10, corrupt := false }, { pageId := 2, val := 20, corrupt := false }])],
      staged := none, branchCount := 1, checkpointHistory := [], walTail := []
    }
    ∃ rt0,
      lazyOpen 1 baseDisk = .ok rt0 ∧
      let rtBad := admitUnboundedMutant (admitUnboundedMutant rt0 1 10) 2 20
      rtBad.cap = 1 ∧ rtBad.resident.length = 2 ∧ ¬ (rtBad.resident.length ≤ rtBad.cap) := by
  refine ⟨_, rfl, rfl, rfl, by decide⟩

end LazyColdReopen
