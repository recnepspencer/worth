/- Assumptions & Code-Path Map
System guarantee: copy-on-write 4 KiB index-block checkpoints recover the exact
published slot-to-page mapping across crashes at every write/sync/root/manifest
boundary (`cow_crash_recovery_preserves_mapping`), never overwrite published
blocks (`cow_write_never_clobbers_published_blocks`), scale strictly with dirty
groups (`cow_ordinary_checkpoint_writes_only_dirty_blocks`), and replica
checkpointing never retires WAL ahead of the continuity base while committing
each import in a single atomic manifest update (`replica_wal_never_retired_ahead_of_base`,
`replica_continuity_recoverable_after_crash`, `replica_single_manifest_commit_atomic`).
Assumptions: `atomic_replace` of `manifest` and `index-<gen>` is atomic once
data blocks are synced by `sync_full`; crash truncates only unsynced appends
past `syncedBlocks`.
Modeled paths: crates/worth-store/src/pages/node_store.rs PagedNodeStore.checkpoint,
crates/worth-store/src/pages/node_store.rs PagedNodeStore.published,
crates/worth-store/src/pages/cow_encode.rs encode_incremental,
crates/worth-store/src/recovery/mod.rs load_pages,
crates/worth-store/src/replica/checkpoint.rs ReplicaStore.checkpoint_state,
crates/worth-store/src/replica/extension.rs ReplicaStore.commit_import,
crates/worth-store/src/replica/mod.rs ReplicaStore.restart.
Unmodeled: CRC32C checksums, multi-level internal block fanout arithmetic,
in-memory CLOCK frame eviction, and OS page-cache scheduling.

Rust witnesses:
  crates/worth-store/tests/suite/formal_vectors/cow_recovery.rs::replica_checkpoint_and_single_manifest_import_matches_the_lean_vector
  crates/worth-store/tests/suite/formal_vectors/cow_recovery.rs::cow_index_recovery_matches_the_lean_vector
-/
namespace CowIndexRecovery

structure CowBlock where
  slotGroup : Nat
  value : Nat
  deriving DecidableEq, Repr

structure IndexRoot where
  gen : Nat
  ptrs : List (Nat × Nat)
  deriving DecidableEq, Repr

structure PendingCow where
  nextGen : Nat
  nextPtrs : List (Nat × Nat)
  deriving DecidableEq, Repr

structure CowState where
  arena : List CowBlock
  syncedBlocks : Nat
  published : IndexRoot
  pending : Option PendingCow
  stagedRoot : Option IndexRoot
  deriving DecidableEq, Repr

def cowInitial : CowState :=
  { arena := [], syncedBlocks := 0, published := ⟨0, []⟩, pending := none, stagedRoot := none }

def upsertPtr (ptrs : List (Nat × Nat)) (group bid : Nat) : List (Nat × Nat) :=
  (group, bid) :: ptrs.filter (fun p => p.1 != group)

def resolvePtrs (arena : List CowBlock) (ptrs : List (Nat × Nat)) (group : Nat) : Option Nat :=
  match ptrs.find? (fun p => p.1 == group) with
  | none => none
  | some (_, bid) => (arena[bid]?).map (·.value)

def allSynced (synced : Nat) (ptrs : List (Nat × Nat)) : Prop :=
  ∀ p ∈ ptrs, p.2 < synced

def appendDirtyGroup (s : CowState) (group value : Nat) : CowState :=
  let bid := s.arena.length
  let base := match s.pending with
    | some p => p
    | none => ⟨s.published.gen + 1, s.published.ptrs⟩
  { s with
    arena := s.arena ++ [⟨group, value⟩]
    pending := some ⟨base.nextGen, upsertPtr base.nextPtrs group bid⟩ }

def applyDirtyGroups (s : CowState) (dirty : List (Nat × Nat)) : CowState :=
  dirty.foldl (fun st (g, v) => appendDirtyGroup st g v) s

inductive CowStep : CowState → CowState → Prop where
  | writeDirty (s : CowState) (group value : Nat) :
      CowStep s (appendDirtyGroup s group value)
  | syncBlocks (s : CowState) :
      CowStep s { s with syncedBlocks := s.arena.length }
  | writeIndexRoot (s : CowState) (p : PendingCow)
      (hasPending : s.pending = some p)
      (synced : allSynced s.syncedBlocks p.nextPtrs) :
      CowStep s { s with stagedRoot := some ⟨p.nextGen, p.nextPtrs⟩ }
  | swapManifest (s : CowState) (root : IndexRoot)
      (hasStaged : s.stagedRoot = some root) :
      CowStep s { s with published := root, pending := none, stagedRoot := none }
  | crash (s : CowState) :
      CowStep s { s with
        arena := s.arena.take s.syncedBlocks
        pending := none
        stagedRoot := none }

inductive CowReachable : CowState → Prop where
  | init : CowReachable cowInitial
  | step {s t : CowState} : CowReachable s → CowStep s t → CowReachable t

def CowInv (s : CowState) : Prop :=
  s.syncedBlocks ≤ s.arena.length ∧
  allSynced s.syncedBlocks s.published.ptrs ∧
  (∀ r, s.stagedRoot = some r → allSynced s.syncedBlocks r.ptrs)

theorem cow_inv_preserved {s t : CowState} (h : CowInv s) (step : CowStep s t) : CowInv t := by
  rcases h with ⟨hbound, hpub, hstaged⟩
  cases step with
  | writeDirty group value =>
    refine ⟨?_, hpub, hstaged⟩
    simp [appendDirtyGroup]
    omega
  | syncBlocks =>
    refine ⟨Nat.le_refl _, ?_, ?_⟩
    · intro p hp
      exact Nat.lt_of_lt_of_le (hpub p hp) hbound
    · intro r hr p hp
      exact Nat.lt_of_lt_of_le (hstaged r hr p hp) hbound
  | writeIndexRoot p _ hsynced =>
    refine ⟨hbound, hpub, ?_⟩
    intro r hr
    cases hr
    exact hsynced
  | swapManifest root hhas =>
    refine ⟨hbound, hstaged root hhas, ?_⟩
    intro r hr
    cases hr
  | crash =>
    refine ⟨?_, hpub, ?_⟩
    · simp [List.length_take, Nat.min_eq_left hbound]
    · intro r hr
      cases hr

theorem cow_published_root_always_synced {s : CowState} (h : CowReachable s) :
    s.syncedBlocks ≤ s.arena.length ∧ allSynced s.syncedBlocks s.published.ptrs := by
  have hinv : CowInv s := by
    induction h with
    | init =>
      refine ⟨Nat.le_refl 0, ?_, ?_⟩
      · intro p hp; cases hp
      · intro r hr; cases hr
    | step _ st ih => exact cow_inv_preserved ih st
  exact ⟨hinv.1, hinv.2.1⟩

theorem take_getElem?_eq {α : Type} (xs : List α) (n i : Nat) (hi : i < n) :
    (xs.take n)[i]? = xs[i]? := by
  induction xs generalizing n i with
  | nil => simp
  | cons x xs ih =>
    cases n with
    | zero => omega
    | succ n =>
      cases i with
      | zero => simp
      | succ i =>
        simp only [List.take_succ_cons, List.getElem?_cons_succ]
        exact ih n i (by omega)

theorem cow_crash_recovery_preserves_mapping {s : CowState} (h : CowReachable s) (group : Nat) :
    resolvePtrs (s.arena.take s.syncedBlocks) s.published.ptrs group =
      resolvePtrs s.arena s.published.ptrs group := by
  have ⟨_, hpub⟩ := cow_published_root_always_synced h
  unfold resolvePtrs
  cases hfind : s.published.ptrs.find? (fun p => p.1 == group) with
  | none => rfl
  | some p =>
    have hmem : p ∈ s.published.ptrs := List.mem_of_find?_eq_some hfind
    have hlt : p.2 < s.syncedBlocks := hpub p hmem
    simp [take_getElem?_eq s.arena s.syncedBlocks p.2 hlt]

theorem cow_write_never_clobbers_published_blocks (s : CowState) (group value : Nat)
    (i : Nat) (hi : i < s.arena.length) :
    (appendDirtyGroup s group value).arena[i]? = s.arena[i]? := by
  simp only [appendDirtyGroup]
  rw [List.getElem?_append_left hi]

theorem cow_ordinary_checkpoint_writes_only_dirty_blocks
    (s : CowState) (dirty : List (Nat × Nat)) :
    (applyDirtyGroups s dirty).arena.length = s.arena.length + dirty.length := by
  induction dirty generalizing s with
  | nil => simp [applyDirtyGroups]
  | cons hd tl ih =>
    change (applyDirtyGroups (appendDirtyGroup s hd.1 hd.2) tl).arena.length =
      s.arena.length + (tl.length + 1)
    rw [ih (appendDirtyGroup s hd.1 hd.2)]
    simp [appendDirtyGroup]
    omega

/- Part B: Replica Checkpointing and WAL-Retirement Safety -/

structure ReplicaState where
  base : Nat
  durable : Nat
  walFirst : Nat
  walTip : Nat
  manifestWrites : Nat
  deriving DecidableEq, Repr

def replicaInstalled (baseLsn : Nat) : ReplicaState :=
  { base := baseLsn
    durable := baseLsn
    walFirst := baseLsn + 1
    walTip := baseLsn
    manifestWrites := 1 }

def walImport (s : ReplicaState) : ReplicaState :=
  { s with walTip := s.durable + 1 }

def publishImport (s : ReplicaState) : ReplicaState :=
  { s with durable := s.walTip, manifestWrites := s.manifestWrites + 1 }

def checkpointAndRetire (s : ReplicaState) : ReplicaState :=
  { s with
    base := s.durable
    walFirst := s.durable + 1
    manifestWrites := s.manifestWrites + 1 }

def replicaCrashRecover (s : ReplicaState) : ReplicaState :=
  { s with walTip := s.durable }

inductive ReplicaStep : ReplicaState → ReplicaState → Prop where
  | importWal (s : ReplicaState) (clean : s.walTip = s.durable) :
      ReplicaStep s (walImport s)
  | publishOne (s : ReplicaState) (staged : s.walTip = s.durable + 1) :
      ReplicaStep s (publishImport s)
  | checkpoint (s : ReplicaState) (clean : s.walTip = s.durable) :
      ReplicaStep s (checkpointAndRetire s)
  | crash (s : ReplicaState) :
      ReplicaStep s (replicaCrashRecover s)

inductive ReplicaReachable (base0 : Nat) : ReplicaState → Prop where
  | init : ReplicaReachable base0 (replicaInstalled base0)
  | step {s t : ReplicaState} : ReplicaReachable base0 s → ReplicaStep s t → ReplicaReachable base0 t

theorem replica_wal_never_retired_ahead_of_base {base0 : Nat} {s : ReplicaState}
    (h : ReplicaReachable base0 s) :
    s.walFirst ≤ s.base + 1 ∧ s.base ≤ s.durable ∧ s.durable ≤ s.walTip := by
  induction h with
  | init =>
    simp [replicaInstalled]
  | step _ st ih =>
    rcases ih with ⟨h1, h2, h3⟩
    cases st with
    | importWal clean =>
      simp [walImport]; omega
    | publishOne staged =>
      simp [publishImport]; omega
    | checkpoint clean =>
      simp [checkpointAndRetire]; omega
    | crash =>
      simp [replicaCrashRecover]; omega

theorem replica_continuity_recoverable_after_crash {base0 : Nat} {s : ReplicaState}
    (h : ReplicaReachable base0 s) (lsn : Nat)
    (hgt : s.base < lsn) (hle : lsn ≤ s.durable) :
    (replicaCrashRecover s).walFirst ≤ lsn ∧ lsn ≤ (replicaCrashRecover s).walTip := by
  have ⟨h1, _, _⟩ := replica_wal_never_retired_ahead_of_base h
  simp only [replicaCrashRecover]
  omega

theorem replica_single_manifest_commit_atomic (s : ReplicaState) :
    (publishImport (walImport s)).manifestWrites = s.manifestWrites + 1 ∧
    (publishImport (walImport s)).durable = s.durable + 1 := by
  simp [publishImport, walImport]

/- Executable Conformance Vectors -/

def cowTraceAfter (s0 : CowState) : List Nat :=
  let s1 := applyDirtyGroups s0 [(0, 10), (1, 20)]
  let s2 := { s1 with syncedBlocks := s1.arena.length }
  let r1 := match s2.pending with
    | some p => ⟨p.nextGen, p.nextPtrs⟩
    | none => s2.published
  let s3 := { s2 with published := r1, pending := none, stagedRoot := none }
  -- Dirty write on group 0 only (group 1 untouched), followed by crash BEFORE manifest swap.
  let s4 := applyDirtyGroups s3 [(0, 99)]
  let crashed := { s4 with arena := s4.arena.take s4.syncedBlocks, pending := none, stagedRoot := none }
  -- Retry dirty write on group 0, sync, and swap manifest -> group 0 updated, group 1 preserved.
  let s5 := applyDirtyGroups crashed [(0, 42)]
  let s6 := { s5 with syncedBlocks := s5.arena.length }
  let r2 := match s6.pending with
    | some p => ⟨p.nextGen, p.nextPtrs⟩
    | none => s6.published
  let s7 := { s6 with published := r2, pending := none, stagedRoot := none }
  [ s3.arena.length,
    s4.arena.length - s3.arena.length,
    (resolvePtrs crashed.arena crashed.published.ptrs 0).getD 0,
    (resolvePtrs crashed.arena crashed.published.ptrs 1).getD 0,
    s7.published.gen,
    (resolvePtrs s7.arena s7.published.ptrs 0).getD 0,
    (resolvePtrs s7.arena s7.published.ptrs 1).getD 0 ]

def cowRecoveryVector : List Nat := [2, 1, 10, 20, 2, 42, 20]

theorem cow_recovery_vector_conforms : cowTraceAfter cowInitial = cowRecoveryVector := by
  decide

def replicaTrace : List Nat :=
  let s0 := replicaInstalled 10
  let s1 := publishImport (walImport s0)
  let s2 := publishImport (walImport s1)
  let s3 := checkpointAndRetire s2
  let s4 := walImport s3 -- uncommitted WAL tail 13
  let recovered := replicaCrashRecover s4
  let s5 := publishImport (walImport recovered)
  [ s2.durable, s2.manifestWrites, s3.base, s3.walFirst, recovered.walTip, recovered.durable, s5.durable, s5.manifestWrites ]

def replicaCheckpointVector : List Nat := [12, 3, 12, 13, 12, 12, 13, 5]

theorem replica_checkpoint_vector_conforms : replicaTrace = replicaCheckpointVector := by
  decide

#print axioms cow_crash_recovery_preserves_mapping
#print axioms replica_continuity_recoverable_after_crash
end CowIndexRecovery
