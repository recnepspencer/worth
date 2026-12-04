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

Extent retirement. Each checkpoint displaces the previous checkpoint's
section extents; its reclaim pass retires them unless releasing a range would
grow the arena's free-range index past half its budget. The Home funded the
64 KiB default index (15 ranges), so after 8 holes no displaced extent could
retire (`default_index_defers_the_ninth_hole`): garbage then accumulated with
every checkpoint (`deferred_garbage_accumulates`) until retained growth was
exhausted and writes were refused near commit 1,450. The Home now funds a
1 MiB index (255 ranges, `home_index_retires_up_to_the_batch_share`). A
batch still reserves at most seven ranges (`batch_share_bounded`): sized by
the index, a 127-extent checkpoint batch framed past its 64 MiB WAL segment.
Releases keep that share free (`release_keeps_batch_share`), the rule is
unchanged for every budget up to the default (`small_budget_rule_unchanged`),
and a
retiring checkpoint keeps garbage within one checkpoint's displacement however
many checkpoints run (`retired_garbage_bounded`).

Managed-run ledger. A plain commit retains one run and, at the next
admission, records the previous run's clean release. Before, the released
row stayed until a host discharge (`old_ledger_grows`: N rows after N
commits); now a run that completed cleanly with no recorded failure or cold
release is discharged with its release (`new_ledger_bounded`: at most one
row, the live run). Only such rows ever leave (`handoff_keeps_reportable`),
and each satisfies the host discharge's own validation
(`handoff_discharge_is_host_allowed`). Per-commit ledger work (the prepared
clone) is bounded by one row instead of N (`new_commit_cost_bounded`).
-/

-- proof-mirror: workspaces/worth-store/crates/worth-store-application/src/open/physical_admission/profile.rs:31-37 sha256:60c4955ef5a01bf9a74feaad0a50cfc4c07b385a802c2fec96df42a148416fa6
-- proof-mirror: workspaces/worth-store/crates/worth-store-application/src/open/physical_admission/profile.rs:50-56 sha256:f635e2f5d18e99e9a584a3df5d155dc8a1dec61d079962614fcce541d47d143d
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/record_serving/arena/reconstruction.rs:79-81 sha256:15a383e633cb44df67b7b6691e52a686fe882ba399343c7fcb757537aa0f865c
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/record_serving/arena/reconstruction.rs:83-98 sha256:375a07815f183a8d80994cd8956df754d3922727afa320650910052bb738c661
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/record_serving/arena/allocation.rs:233-250 sha256:48387946beb9953ae249cddb095e58557a3014436c69faa7dc5d1d94342f8f0d
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/anchored_records/publication/batch_capacity.rs:31-66 sha256:92ea43717d4ad3d209788d49f9a7412a86a5dffae0833de9cac77f454e5b41a4
-- proof-mirror: workspaces/worth-query/crates/worth-query-execution-obligations/src/query_obligations/managed_run/mod.rs:118-129 sha256:2fb57c38f1155cab075f262959254b36968a2d641a113fd832fa3d1fa6f9b00c
-- proof-mirror: workspaces/worth-query/crates/worth-query-execution-lineage/src/domain_computation/primary_graph/query_obligations/history/managed_run.rs:130-174 sha256:f0f9fc41f854547624cafb4f3e9b28060ccffea5fc2f8ccf002454ab8415d129
namespace SustainedCommitRetention

/-! ## TimeM -/

structure TimeM (α : Type) where
  val : α
  steps : Nat

/-! ## Arena release headroom and checkpoint garbage -/

/-- `arena_range_budget`: free ranges an arena index of `bytes` funds. -/
def rangeBudget (bytes : Nat) : Nat := (bytes - 1024) / 4096

/-- `batch_range_share`: half the budget, at most seven ranges. -/
def batchShare (maximum : Nat) : Nat := if maximum / 2 < 7 then maximum / 2 else 7

/-- `release_keeps_allocation_headroom`: a release that coalesces never grows
the index; otherwise one batch's share stays free for its reservations. -/
def keepsHeadroom (free after reservations maximum : Nat) : Bool :=
  decide (after ≤ free) || decide (after + reservations + batchShare maximum ≤ maximum)

/-- The rule before this change kept half the budget free. -/
def keepsHalf (free after reservations maximum : Nat) : Bool :=
  decide (after ≤ free) || decide (after + reservations + maximum / 2 ≤ maximum)

def defaultIndexBytes : Nat := 64 * 1024
def homeIndexBytes : Nat := 1024 * 1024

theorem default_budget : rangeBudget defaultIndexBytes = 15 := by decide
theorem home_budget : rangeBudget homeIndexBytes = 255 := by decide

/-- The measured cliff: 8 holes, a release that adds a ninth, no reservation. -/
theorem default_index_defers_the_ninth_hole :
    keepsHeadroom 8 9 0 (rangeBudget defaultIndexBytes) = false := by decide

/-- Under the Home budget a new hole retires while fewer than 248 ranges are free
(at most 248 after the release). -/
theorem home_index_retires_up_to_the_batch_share (holes : Nat) (h : holes + 1 ≤ 248) :
    keepsHeadroom holes (holes + 1) 0 (rangeBudget homeIndexBytes) = true := by
  simp [keepsHeadroom, batchShare, home_budget]; omega

/-- Every budget of at most 15 ranges (the default among them) keeps exactly
the rule it had: the batch share is still half the budget. -/
theorem small_budget_rule_unchanged (f a r m : Nat) (hm : m ≤ 15) :
    keepsHeadroom f a r m = keepsHalf f a r m := by
  have : batchShare m = m / 2 := by unfold batchShare; split <;> omega
  simp [keepsHeadroom, keepsHalf, this]

/-- A batch never plans more than seven extent ranges, whatever the budget. -/
theorem batch_share_bounded (m : Nat) : batchShare m ≤ 7 := by
  unfold batchShare; split <;> omega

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
    (247, 248, 0, 255, true), (248, 249, 0, 255, false), (200, 201, 48, 255, false),
    (200, 201, 47, 255, true) ]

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

/-- One plain commit: record the previous run's clean release, retain the next. -/
def commitOld (n : Nat) (l : List Run) : List Run :=
  ⟨n + 1, .active, false, false⟩ :: handoffOld n .completedClean l

def commitNew (n : Nat) (l : List Run) : List Run :=
  ⟨n + 1, .active, false, false⟩ :: handoffNew n .completedClean l

/-- `n` plain commits from the first retained run (identity 1). -/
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

end SustainedCommitRetention
