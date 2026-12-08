/-
Sustained commits: checkpoint extent retirement under the Home's arena index
budget, and the bounded managed-run ledger.

Mirrors
  workspaces/worth-store/crates/worth-store-application/src/open/physical_admission/
    profile.rs           `ARENA_INDEX_BYTES`, `placement`                -> `homeIndexBytes`
  workspaces/worth-store/crates/worth-store/src/physical_runtime/record_serving/arena/
    reconstruction.rs    `arena_range_budget`, `batch_range_share`        -> `rangeBudget`, `batchShare`
    allocation.rs        `release_keeps_allocation_headroom`             -> `keepsHeadroom`
  workspaces/worth-query/crates/worth-query-execution-obligations/src/query_obligations/
    managed_run/mod.rs   `QueryManagedRunPosture::completed_cleanly`     -> `Posture.completedCleanly`
  workspaces/worth-query/crates/worth-query-execution-lineage/src/domain_computation/
    primary_graph/query_obligations/history/managed_run.rs
                         `record_managed_run_handoff`                     -> `handoffNew`

Extent retirement retains a memory bound for the index. WAL wire-byte
admission is independent of its range count. Checkpoint maintenance may drain
dense arenas whose holes would otherwise fill the range index.

Staged publications also advance physical checkpoints when the idempotency
registry needs capacity. A durable generation change lets the registry
compact expired terminal bindings while retaining their live retry window.

Durable managed runs still record handoff and discharge. A resource-free
atomic execution holds a process-local lease until completion, with no
journal transition on the clean path.
-/

-- proof-mirror: workspaces/worth-store/crates/worth-store-application/src/open/physical_admission/profile.rs:25-25 sha256:4fcc405102a98eadedee1fcdf351221565a04a5a5549e6eb8af7dbba755221a2
-- proof-mirror: workspaces/worth-store/crates/worth-store-application/src/open/physical_admission/profile.rs:54-60 sha256:f635e2f5d18e99e9a584a3df5d155dc8a1dec61d079962614fcce541d47d143d
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/record_serving/arena/reconstruction.rs:79-81 sha256:15a383e633cb44df67b7b6691e52a686fe882ba399343c7fcb757537aa0f865c
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/record_serving/arena/reconstruction.rs:83-86 sha256:6680a5f6e47d7d5db3e74c888e1949fa8acc9752f2144ab5634690fc661e8988
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/record_serving/arena/allocation.rs:234-251 sha256:48387946beb9953ae249cddb095e58557a3014436c69faa7dc5d1d94342f8f0d
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/anchored_records/publication/batch_capacity.rs:23-50 sha256:d1af18496225b2a80fe98a6fea0a8e1be11a86337ff022dbff0e9df3ff33351f
-- proof-mirror: workspaces/worth-query/crates/worth-query-execution-obligations/src/query_obligations/managed_run/mod.rs:118-129 sha256:2fb57c38f1155cab075f262959254b36968a2d641a113fd832fa3d1fa6f9b00c
-- proof-mirror: workspaces/worth-query/crates/worth-query-execution-lineage/src/domain_computation/primary_graph/query_obligations/history/managed_run.rs:121-171 sha256:47f690fbf4936da9bfb0788ab6d2795ebfed87facff857fa8a687de71a70b39f
-- proof-mirror: workspaces/worth-query/crates/worth-query-execution-runtime/src/domain_computation/managed_run/durable_custody.rs:270-279 sha256:f136cde9e41f7341a17d1e59e8cfb75fd4ed692e1ea4b2956d4d4bab1a502107
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/record_serving/publication/director/checkpoint/mod.rs:85-88 sha256:d96b571b062b1afa260aabf54fd4c1f8af7548b5a1d920f24cb43350301318fe
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/durability/retention/publication_group.rs:112-139 sha256:103541f419f47dd83176d5c1f793e45ad5a16e85e0f5a2b4a56a8416f634545a
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/anchored_publication/retention.rs:14-157 sha256:4b4745a64df983ab5050ef7cfb2cd857af2c3baf938f7e117ad85ec601f0ed60
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/durability/mutation/idempotency/runtime_owner/binding_cadence.rs:8-21 sha256:ac346bd7fb53e1d5fc85b6ba2effe14e24ac9ea2c8aef29b61b03e2342aae601
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/durability/mutation/idempotency/runtime_owner/binding_cadence.rs:33-56 sha256:53e54a4a91eb5a360f4ad28eb32193c439bb27f05f6c217455f9a41b72ffa3be
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/durability/mutation/idempotency/binding_compaction.rs:190-227 sha256:24c771660b207b876c657070305145e62c874e0c5fe3dc5ccdfe15c6e7b16361
namespace SustainedCommitRetention

/-! ## WAL growth between staged writes -/

/-- The retained-growth gate checks the combined charge before the next
    write. Only covered WAL reclaimed by the Store can reduce that charge. -/
def growthAfterReclaim (charged reclaimed next : Nat) : Nat :=
  charged - reclaimed + next

theorem half_limit_leaves_step_room (charged next limit : Nat)
    (below : 2 * charged < limit) (step : 2 * next ≤ limit) :
    charged + next ≤ limit := by omega

theorem reclaimed_step_fits (charged reclaimed next limit : Nat)
    (admitted : charged ≤ limit) (refund : next ≤ reclaimed) (step : next ≤ limit) :
    growthAfterReclaim charged reclaimed next ≤ limit := by
  unfold growthAfterReclaim
  omega

/-- Keeping the pre-checkpoint charge refuses the next step in this state.
    Reclaiming a covered prefix admits it without changing the ceiling. -/
theorem staging_without_reclaim_exhausts_growth :
    11 + 2 > 12 ∧ growthAfterReclaim 11 4 2 ≤ 12 := by decide

/-! ## Binding pressure between staged writes -/

/-- The registry schedules a checkpoint by remaining binding capacity and
    admissions since the last checkpoint, with a full-registry recovery case. -/
def bindingCheckpointDue (limit live admitted retention : Nat) (retirable : Bool) : Bool :=
  decide (max ((limit - live) / (retention + 1)) 1 ≤ admitted) ||
    (decide (limit ≤ live) && retirable)

theorem full_registry_with_retirable_bindings_needs_checkpoint (limit live admitted retention : Nat)
    (full : limit ≤ live) : bindingCheckpointDue limit live admitted retention true = true := by
  simp [bindingCheckpointDue, full]

theorem staging_without_binding_pressure_would_refuse :
    bindingCheckpointDue 24 4 4 4 true = true ∧
    ¬ 24 < 24 ∧ bindingCheckpointDue 24 24 0 4 true = true := by decide

/-- Settled, unpinned bindings with a previously compacted terminal fate
    remain in the registry until their lease expires at a durable cut. -/
def compactedLeases (cut : Nat) (expiryGenerations : List Nat) : List Nat :=
  expiryGenerations.filter (fun expiry => decide (cut < expiry))

theorem compaction_keeps_live_retry (cut expiry : Nat) (leases : List Nat)
    (held : expiry ∈ leases) (live : cut < expiry) :
    expiry ∈ compactedLeases cut leases := by
  simp [compactedLeases, held, live]

theorem compaction_retires_expired_retry (cut expiry : Nat) (leases : List Nat)
    (expired : expiry ≤ cut) : expiry ∉ compactedLeases cut leases := by
  have inactive : ¬ cut < expiry := by omega
  simp [compactedLeases, inactive]

/-! ## TimeM -/

structure TimeM (α : Type) where
  val : α
  steps : Nat

/-! ## Arena release headroom and checkpoint garbage -/

/-- `arena_range_budget`: free ranges an arena index of `bytes` funds. -/
def rangeBudget (bytes : Nat) : Nat := (bytes - 1024) / 4096

/-- `batch_range_share`: the portion of the index kept for allocations. -/
def batchShare (maximum : Nat) : Nat := maximum / 2

/-- `release_keeps_allocation_headroom`: a release that coalesces never grows
the index; otherwise one batch's share stays free for its reservations. -/
def keepsHeadroom (free after reservations maximum : Nat) : Bool :=
  decide (after ≤ free) || decide (after + reservations + batchShare maximum ≤ maximum)

def defaultIndexBytes : Nat := 64 * 1024
def homeIndexBytes : Nat := 1024 * 1024

theorem default_budget : rangeBudget defaultIndexBytes = 15 := by decide
theorem home_budget : rangeBudget homeIndexBytes = 255 := by decide

/-- The measured cliff: 8 holes, a release that adds a ninth, no reservation. -/
theorem default_index_defers_the_ninth_hole :
    keepsHeadroom 8 9 0 (rangeBudget defaultIndexBytes) = false := by decide

/-- The Home makes 128 free entries available before a growing release
would take space from the reservations share. -/
theorem home_index_retires_up_to_the_batch_share (holes : Nat) (h : holes + 1 ≤ 128) :
    keepsHeadroom holes (holes + 1) 0 (rangeBudget homeIndexBytes) = true := by
  simp [keepsHeadroom, batchShare, home_budget]; omega

theorem batch_share_bounded (m : Nat) : 2 * batchShare m ≤ m := by
  unfold batchShare
  omega

theorem coalescing_release_always_retires (free after r m : Nat) (h : after ≤ free) :
    keepsHeadroom free after r m = true := by
  simp [keepsHeadroom, h]

/-- An admitted growing release always leaves one batch's share free. -/
theorem release_keeps_batch_share (free after r m : Nat) (hk : keepsHeadroom free after r m = true)
    (hg : free < after) : after + r + batchShare m ≤ m := by
  simp [keepsHeadroom] at hk; omega

/-- One checkpoint cycle: the checkpoint retires the garbage displaced before
it (unless retirement is deferred) and displaces `d` more of its own. -/
def cycle (deferred : Bool) (garbage d : Nat) : Nat := (if deferred then garbage else 0) + d

def garbageAfter (deferred : Bool) : List Nat → Nat
  | [] => 0
  | d :: ds => cycle deferred (garbageAfter deferred ds) d

def total : List Nat → Nat
  | [] => 0
  | d :: ds => d + total ds

/-- Retiring each cycle bounds garbage by one checkpoint's displacement,
however many checkpoints ran. -/
theorem retired_garbage_bounded (ds : List Nat) (bound : Nat) (hb : ∀ d ∈ ds, d ≤ bound) :
    garbageAfter false ds ≤ bound := by
  cases ds with
  | nil => simp [garbageAfter]
  | cons d ds => simp [garbageAfter, cycle]; exact hb d (by simp)

/-- Deferred retirement keeps every displacement charged: garbage is the sum. -/
theorem deferred_garbage_accumulates (ds : List Nat) : garbageAfter true ds = total ds := by
  induction ds with
  | nil => rfl
  | cons d ds ih => simp [garbageAfter, cycle, total, ih]; omega

/-- Decided vectors the Rust court `release_headroom_reproduces_the_lean_model_vectors`
replays: (free ranges, ranges after release, reservations, budget, retires). -/
def headroomVectors : List (Nat × Nat × Nat × Nat × Bool) :=
  [ (8, 9, 0, 15, false), (7, 8, 0, 15, true), (8, 8, 0, 15, true), (8, 7, 0, 15, true),
    (127, 128, 0, 255, true), (128, 129, 0, 255, false), (100, 101, 28, 255, false),
    (100, 101, 27, 255, true) ]

theorem headroomVectors_spec :
    headroomVectors.all (fun (f, a, r, m, k) => keepsHeadroom f a r m == k) = true := by decide

/-! ## Managed-run ledger -/

inductive Posture where
  | active
  /-- `DirectCleanup { Completed, CleanupComplete, released }`. -/
  | completedClean
  /-- A released terminal that still reports something (failed, cancelled, ...). -/
  | releasedReportable
  /-- A terminal whose release is still outstanding. -/
  | pending
  deriving DecidableEq

def Posture.released : Posture → Bool
  | .completedClean | .releasedReportable => true
  | .active | .pending => false

def Posture.completedCleanly : Posture → Bool
  | .completedClean => true
  | _ => false

structure Run where
  id : Nat
  posture : Posture
  recovery : Bool
  cold : Bool

def setPosture (id : Nat) (p : Posture) : List Run → List Run
  | [] => []
  | r :: rs => if r.id = id then { r with posture := p } :: rs else r :: setPosture id p rs

def dropRun (id : Nat) : List Run → List Run
  | [] => []
  | r :: rs => if r.id = id then rs else r :: dropRun id rs

def findRun (id : Nat) : List Run → Option Run
  | [] => none
  | r :: rs => if r.id = id then some r else findRun id rs

/-- The host discharge's validation: the row exists and is released. -/
def hostMayDischarge (id : Nat) (l : List Run) : Bool :=
  match findRun id l with
  | some r => r.posture.released || r.cold
  | none => false

def handoffOld (id : Nat) (p : Posture) (l : List Run) : List Run := setPosture id p l

/-- `record_managed_run_handoff`: Handoff, then Discharge for a clean completion. -/
def handoffNew (id : Nat) (p : Posture) (l : List Run) : List Run :=
  let l' := setPosture id p l
  match findRun id l with
  | some r => if p.completedCleanly && !r.recovery && !r.cold then dropRun id l' else l'
  | none => l'

theorem findRun_setPosture (id : Nat) (p : Posture) (l : List Run) (r : Run)
    (h : findRun id l = some r) : findRun id (setPosture id p l) = some { r with posture := p } := by
  induction l with
  | nil => simp [findRun] at h
  | cons x xs ih =>
    unfold findRun at h; unfold setPosture
    by_cases hx : x.id = id
    · simp only [hx, ↓reduceIte] at h ⊢; cases h; simp [findRun, hx]
    · simp only [hx, ↓reduceIte] at h ⊢; simp [findRun, hx, ih h]

/-- Every row the new handoff removes is one the host could already discharge. -/
theorem handoff_discharge_is_host_allowed (id : Nat) (p : Posture) (l : List Run) (r : Run)
    (h : findRun id l = some r) (hc : p.completedCleanly = true) :
    hostMayDischarge id (handoffOld id p l) = true := by
  unfold hostMayDischarge handoffOld
  rw [findRun_setPosture id p l r h]
  cases p <;> simp_all [Posture.completedCleanly, Posture.released]

theorem length_setPosture (id : Nat) (p : Posture) (l : List Run) :
    (setPosture id p l).length = l.length := by
  induction l with
  | nil => rfl
  | cons x xs ih => unfold setPosture; split <;> simp [ih]

/-- A row that is live, unreleased, reportable, recovered or cold-released is
never removed: the new handoff differs from the old only by a clean discharge. -/
theorem handoff_keeps_reportable (id : Nat) (p : Posture) (l : List Run) :
    handoffNew id p l = handoffOld id p l ∨
      (p.completedCleanly = true ∧ ∃ r, findRun id l = some r ∧ r.recovery = false ∧
        r.cold = false ∧ handoffNew id p l = dropRun id (handoffOld id p l)) := by
  unfold handoffNew handoffOld
  split
  · rename_i r hr
    by_cases hd : (p.completedCleanly && !r.recovery && !r.cold) = true
    · right
      simp only [Bool.and_eq_true, Bool.not_eq_true'] at hd
      exact ⟨hd.1.1, r, hr, hd.1.2, hd.2, by simp [hd]⟩
    · left; simp only [hd]; rfl
  · left; rfl

/-- One commit with durable managed custody records the previous handoff and retains the next. -/
def commitOld (n : Nat) (l : List Run) : List Run :=
  ⟨n + 1, .active, false, false⟩ :: handoffOld n .completedClean l

def commitNew (n : Nat) (l : List Run) : List Run :=
  ⟨n + 1, .active, false, false⟩ :: handoffNew n .completedClean l

/-- `n` durable managed commits from the first retained run (identity 1). -/
def runOld : Nat → List Run
  | 0 => [⟨1, .active, false, false⟩]
  | n + 1 => commitOld (n + 1) (runOld n)

def runNew : Nat → List Run
  | 0 => [⟨1, .active, false, false⟩]
  | n + 1 => commitNew (n + 1) (runNew n)

theorem old_ledger_grows (n : Nat) : (runOld n).length = n + 1 := by
  induction n with
  | zero => rfl
  | succ n ih => simp [runOld, commitOld, handoffOld, length_setPosture, ih]

theorem runNew_shape (n : Nat) : runNew n = [⟨n + 1, .active, false, false⟩] := by
  induction n with
  | zero => rfl
  | succ n ih =>
    simp [runNew, commitNew, handoffNew, ih, findRun, setPosture, dropRun,
      Posture.completedCleanly]

theorem new_ledger_bounded (n : Nat) : (runNew n).length ≤ 1 := by
  rw [runNew_shape]; simp

/-- The live run is never lost: the newest retained run is always present and active. -/
theorem new_ledger_keeps_live_run (n : Nat) :
    findRun (n + 1) (runNew n) = some ⟨n + 1, .active, false, false⟩ := by
  rw [runNew_shape]; simp [findRun]

/-- Per-commit ledger work: the prepared clone visits every row. -/
def commitCost (l : List Run) : TimeM (List Run) := ⟨l, l.length⟩

theorem new_commit_cost_bounded (n : Nat) : (commitCost (runNew n)).steps ≤ 1 :=
  new_ledger_bounded n

theorem old_commit_cost_grows (n : Nat) : (commitCost (runOld n)).steps = n + 1 :=
  old_ledger_grows n

/-- Decided `completed_cleanly` vectors the Rust court
`completed_cleanly_reproduces_the_lean_model_vectors` replays. -/
def postureVectors : List (Posture × Bool) :=
  [(.active, false), (.completedClean, true), (.releasedReportable, false), (.pending, false)]

theorem postureVectors_spec :
    postureVectors.all (fun (p, d) => p.completedCleanly == d) = true := by decide

/-- The clean atomic path releases its branch lease by dropping it. -/
def releaseAtomicLease (ledger : List Run) : TimeM (List Run) := ⟨ledger, 1⟩

theorem clean_atomic_lease_does_no_journal_work (ledger : List Run) :
    (releaseAtomicLease ledger).val = ledger ∧ (releaseAtomicLease ledger).steps = 1 := by
  simp [releaseAtomicLease]

end SustainedCommitRetention
