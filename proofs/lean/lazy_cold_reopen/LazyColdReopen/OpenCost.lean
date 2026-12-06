-- proof-mirror: crates/worth-relational-durability/src/durability/medium_recovery_readmission.rs:31-68 sha256:198ca3b1ed776edb8b62e5747b4aac30d1be9dcab174ee03e351b15711ea3bf3
-- proof-mirror: crates/worth-relational-durability/src/durability/medium_recovery_readmission.rs:92-107 sha256:11360ec77170ae5081cb2f5f99f3a76718edd581a56cdfa437a0e2fdf69d8475
-- proof-mirror: crates/worth-relational-indexes/src/indexes/authority/checkpoint_admission.rs:135-204 sha256:f87be35731f4246815f1e338a6cc6a8c903b34e137c3efa5d31665edcac1cb03
-- proof-mirror: workspaces/worth-store/crates/worth-store-application/src/checkpoint/selected_source.rs:52-100 sha256:0428d97e4bf07caed7513307bc48b0efd14a74f884823397994784e872ea1716
-- proof-mirror: crates/worth-relational-branch/src/runtime/state/subsystems/history_recovery_lineage.rs:22-68 sha256:5e384716fe1ba7318436e1a1ed1213e271a8dbf390288e1f7cc934f3be04c07d
-- proof-mirror: crates/worth-relational-indexes/src/indexes/authority/checkpoint_admission.rs:261-289 sha256:99f38a59fdb903d2f2b9f0638e9cb3a1eff5b7174e811c4d2bbfe9c67b675502
-- proof-mirror: crates/worth-relational-indexes/src/indexes/authority/checkpoint_admission.rs:31-84 sha256:71787af0f1eff45841a0a7196c177a530621036d583c0117ed342b209b2b2a51
-- proof-mirror: crates/worth-relational-durability/src/durability/derived_index_artifacts/cold_checkpoint.rs:227-238 sha256:1592df34989deb5fafc041e66b5c51183ebeb760d44808ba711177b2f33e3f52
-- proof-mirror: crates/worth-relational-indexes/src/runtime/state/subsystems/indexing/checkpoint_image/captured_inputs.rs:45-59 sha256:f3f51357ba7a3e0e41e5f77161b6ac6f15fd8ebb7b1075bb3a32549ae3f3a2d5
-- proof-mirror: crates/worth-relational-durability/src/durability/derived_index_artifacts/original_capture.rs:40-49 sha256:b9f8076918f4298d968f8ca35ce3f66cdc624de4e04bb849aaa504b79b41664d
import LazyColdReopen.TimeM
import LazyColdReopen.Model
import LazyColdReopen.Equivalence
import SemanticGit.WorkspaceRefPreserved

/-!
# Honest Open-Path Cost Model (`TimeM`) (Issue #692)

Models the real `open_directory` passes faithfully:
  1. Root + manifest verification check: `1` step (`O(1)`).
  2. Branch-head / metadata catalog bind: `disk.branchCount` steps (`O(B)`).
     Note: moving checkpoint-envelope / route / catalog rebuilds out of per-row
     or per-envelope eager scans into `O(B)` branch-head binding is explicitly
     part of Issue #692's Rust implementation.
  3. WAL tail scan + sanitization (`torn_tail.rs` terminal truncation, fail
     closed on middle corruption): `≤ walTail.length` steps.
  4. Uncovered WAL tail replay (`lsn > coveredWalLsn`) with per-frame cold-page
     cutover fault footprint (`frameFaultCost : WalFrame → Nat`):
     `O(W + tailFootprint)`, which collapses to **0 cold faults** and `1 + B`
     steps on a clean checkpoint (`walTail = []`), completely independent of
     total checkpointed cold rows `N` and checkpoint history length `C`.

Contrasts with `eagerOpenTimed`, which takes `1 + B + N + W` steps (linear in
total cold rows `N`).
-/
namespace LazyColdReopen

/-- Step-counted WAL sanitization matching `sanitizeWal`: 1 step per inspected frame,
    stopping immediately on `.corrupt` or non-terminal `.torn`. -/
def sanitizeWalTimed : List WalFrame → TimeM (Option (List WalFrame))
  | [] => TimeM.pure (some [])
  | [f] =>
    match f.status with
    | .clean => TimeM.tick (some [f])
    | .torn => TimeM.tick (some [])
    | .corrupt => TimeM.tick none
  | f :: g :: rest =>
    match f.status with
    | .clean =>
      TimeM.bind (TimeM.tick ()) fun _ =>
        TimeM.bind (sanitizeWalTimed (g :: rest)) fun
          | none => TimeM.pure none
          | some tail => TimeM.pure (some (f :: tail))
    | .torn => TimeM.tick none
    | .corrupt => TimeM.tick none

/-- Sum of cold-page cutover faults charged for replaying uncovered WAL frames. -/
def tailFaultCost (faultCost : WalFrame → Nat) : List WalFrame → Nat
  | [] => 0
  | f :: rest => faultCost f + tailFaultCost faultCost rest

/-- Step-counted replay of uncovered WAL frames (`lsn > floor`), charging
    `1 + faultCost f` per uncovered frame (1 replay step + cold cutover faults). -/
def replayUncoveredTimed (faultCost : WalFrame → Nat) (acc : List (Nat × Option Nat)) :
    List WalFrame → TimeM (List (Nat × Option Nat))
  | [] => TimeM.pure acc
  | f :: rest =>
    TimeM.bind (TimeM.cost (1 + faultCost f) (applyHotOp acc f)) fun acc' =>
      replayUncoveredTimed faultCost acc' rest

/-- Honest step-counted lazy `open_directory`:
    - `1` step: root + manifest check
    - `disk.branchCount` steps: branch-head / metadata catalog bind (`O(B)`)
    - `≤ walTail.length` steps: WAL scan & terminal-tail sanitization
    - `uncovered.length + tailFaultCost faultCost uncovered`: uncovered WAL replay
      and cold cutover faults (0 cold faults when `uncovered = []`). -/
def lazyOpenTimed (cap : Nat) (faultCost : WalFrame → Nat) (disk : DiskHome) :
    TimeM (OpenResult LazyRuntime) :=
  TimeM.bind (TimeM.tick disk.rootCorrupt) fun isCorrupt =>
    if isCorrupt then
      TimeM.pure .corruptRoot
    else
      TimeM.bind (TimeM.cost disk.branchCount ()) fun _ =>
        TimeM.bind (sanitizeWalTimed disk.walTail) fun
          | none => TimeM.pure .corruptWal
          | some validWal =>
            let cleanDisk : DiskHome := { disk with walTail := validWal, staged := none }
            let uncov := uncoveredWal cleanDisk.coveredWalLsn validWal
            TimeM.bind (replayUncoveredTimed faultCost [] uncov) fun hot =>
              TimeM.pure (.ok {
                cap := cap
                disk := cleanDisk
                boundRootEpoch := cleanDisk.rootEpoch
                resident := []
                hotOverlay := hot
                openColdFaults := 0
              })

/-- Step-counted eager cold-page hydration: 1 step per checkpointed cold page (`N`). -/
def hydrateColdPagesTimed : List ColdPage → TimeM (List (Nat × ReadResult))
  | [] => TimeM.pure []
  | p :: rest =>
    TimeM.bind (TimeM.tick (p.pageId, if p.corrupt then .corruptColdPage else .found p.val)) fun e =>
      TimeM.bind (hydrateColdPagesTimed rest) fun tail =>
        TimeM.pure (e :: tail)

/-- Step-counted eager WAL overlay over uncovered frames. -/
def applyWalToFullTimed (acc : List (Nat × ReadResult)) :
    List WalFrame → TimeM (List (Nat × ReadResult))
  | [] => TimeM.pure acc
  | f :: rest =>
    let res := match f.op with | .put v => .found v | .del => .missing
    TimeM.bind (TimeM.tick (putAssoc acc f.key res)) fun acc' =>
      applyWalToFullTimed acc' rest

/-- Baseline eager full-Home `open_directory`: root (`1`) + branches (`B`) +
    WAL scan + full cold hydration (`N`) + uncovered WAL overlay. -/
def eagerOpenTimed (disk : DiskHome) : TimeM (OpenResult EagerRuntime) :=
  TimeM.bind (TimeM.tick disk.rootCorrupt) fun isCorrupt =>
    if isCorrupt then
      TimeM.pure .corruptRoot
    else
      TimeM.bind (TimeM.cost disk.branchCount ()) fun _ =>
        TimeM.bind (sanitizeWalTimed disk.walTail) fun
          | none => TimeM.pure .corruptWal
          | some validWal =>
            let cleanDisk : DiskHome := { disk with walTail := validWal, staged := none }
            let uncov := uncoveredWal cleanDisk.coveredWalLsn validWal
            TimeM.bind (hydrateColdPagesTimed cleanDisk.currentColdPages) fun hydrated =>
              TimeM.bind (applyWalToFullTimed hydrated uncov) fun full =>
                TimeM.pure (.ok {
                  disk := cleanDisk
                  rootEpoch := cleanDisk.rootEpoch
                  fullState := full
                })

theorem sanitizeWalTimed_val :
    ∀ (wal : List WalFrame), (sanitizeWalTimed wal).val = sanitizeWal wal
  | [] => rfl
  | [f] => by cases hs : f.status <;> simp [sanitizeWalTimed, sanitizeWal, hs]
  | f :: g :: rest => by
    cases hs : f.status with
    | clean =>
      simp only [sanitizeWalTimed, sanitizeWal, hs, TimeM.bind_val]
      rw [sanitizeWalTimed_val (g :: rest)]
      cases sanitizeWal (g :: rest) <;> rfl
    | torn => simp [sanitizeWalTimed, sanitizeWal, hs]
    | corrupt => simp [sanitizeWalTimed, sanitizeWal, hs]

theorem sanitizeWalTimed_steps_le :
    ∀ (wal : List WalFrame), (sanitizeWalTimed wal).steps ≤ wal.length
  | [] => Nat.le_refl 0
  | [f] => by cases hs : f.status <;> simp [sanitizeWalTimed, hs]
  | f :: g :: rest => by
    cases hs : f.status with
    | clean =>
      have ih := sanitizeWalTimed_steps_le (g :: rest)
      simp only [sanitizeWalTimed, hs, TimeM.bind_steps, TimeM.tick_steps, List.length_cons] at ih ⊢
      cases (sanitizeWalTimed (g :: rest)).val <;> simp only [TimeM.pure_steps] <;> omega
    | torn => simp [sanitizeWalTimed, hs]
    | corrupt => simp [sanitizeWalTimed, hs]

theorem sanitizeWalTimed_clean_steps :
    ∀ (wal : List WalFrame), allClean wal = true → (sanitizeWalTimed wal).steps = wal.length
  | [], _ => rfl
  | [f], hc => by
    simp only [allClean, Bool.and_true, beq_iff_eq] at hc
    simp [sanitizeWalTimed, hc]
  | f :: g :: rest, hc => by
    simp only [allClean, Bool.and_eq_true, beq_iff_eq] at hc
    have hsub : allClean (g :: rest) = true := by
      simp only [allClean, Bool.and_eq_true, beq_iff_eq]; exact hc.2
    have ih := sanitizeWalTimed_clean_steps (g :: rest) hsub
    have hval := sanitizeWalTimed_val (g :: rest)
    have hsan := allClean_sanitizeWal (g :: rest) hsub
    simp only [sanitizeWalTimed, hc.1, TimeM.bind_steps, TimeM.tick_steps,
      hval, hsan, TimeM.pure_steps, ih, List.length_cons]
    omega

theorem replayUncoveredTimed_spec (faultCost : WalFrame → Nat) :
    ∀ (acc : List (Nat × Option Nat)) (wal : List WalFrame),
      (replayUncoveredTimed faultCost acc wal).val = replayWalGo acc wal ∧
      (replayUncoveredTimed faultCost acc wal).steps = wal.length + tailFaultCost faultCost wal
  | acc, [] => ⟨rfl, rfl⟩
  | acc, f :: rest => by
    have ⟨hv, hs⟩ := replayUncoveredTimed_spec faultCost (applyHotOp acc f) rest
    simp only [replayUncoveredTimed, TimeM.bind_val, TimeM.bind_steps, TimeM.cost_val,
      TimeM.cost_steps, replayWalGo, tailFaultCost, List.length_cons]
    exact ⟨hv, by omega⟩

/-- Theorem 1: Honest step-counted `lazyOpenTimed` computes the exact same value as `lazyOpen`. -/
theorem lazyOpenTimed_val_eq_lazyOpen (cap : Nat) (faultCost : WalFrame → Nat) (disk : DiskHome) :
    (lazyOpenTimed cap faultCost disk).val = lazyOpen cap disk := by
  simp only [lazyOpenTimed, lazyOpen, TimeM.bind_val, TimeM.tick_val]
  cases hr : disk.rootCorrupt with
  | true => simp
  | false =>
    simp only [Bool.false_eq_true, ite_false, TimeM.bind_val, sanitizeWalTimed_val]
    cases sanitizeWal disk.walTail with
    | none => rfl
    | some validWal =>
      simp only [TimeM.bind_val, TimeM.pure_val]
      rw [(replayUncoveredTimed_spec faultCost [] (uncoveredWal disk.coveredWalLsn validWal)).1]
      rfl

/-- Theorem 2: Unconditional upper bound on `lazyOpenTimed`:
    `≤ 1 + B + 2 * W + tailFaultCost(uncovered)` (never depends on total cold rows `N`
    or checkpoint history `C`). -/
theorem lazyOpen_steps_bound (cap : Nat) (faultCost : WalFrame → Nat) (disk : DiskHome) :
    (lazyOpenTimed cap faultCost disk).steps ≤
      1 + disk.branchCount + disk.walTail.length +
      match sanitizeWal disk.walTail with
      | none => 0
      | some validWal =>
        (uncoveredWal disk.coveredWalLsn validWal).length +
        tailFaultCost faultCost (uncoveredWal disk.coveredWalLsn validWal) := by
  cases hr : disk.rootCorrupt with
  | true =>
    simp only [lazyOpenTimed, hr, TimeM.bind_steps, TimeM.tick_steps, TimeM.tick_val, ite_true, TimeM.pure_steps]
    omega
  | false =>
    have hsanLe := sanitizeWalTimed_steps_le disk.walTail
    have hsanVal := sanitizeWalTimed_val disk.walTail
    simp only [lazyOpenTimed, hr, TimeM.bind_steps, TimeM.tick_steps, TimeM.tick_val,
      Bool.false_eq_true, ite_false, TimeM.cost_steps]
    rw [hsanVal]
    cases hsan : sanitizeWal disk.walTail with
    | none => simp only [TimeM.pure_steps]; omega
    | some validWal =>
      have ⟨_, hrep⟩ := replayUncoveredTimed_spec faultCost [] (uncoveredWal disk.coveredWalLsn validWal)
      simp only [TimeM.bind_steps, hrep, TimeM.pure_steps]
      omega

/-- Theorem 3: Clean post-checkpoint reopen (`walTail = []`) incurs **0** cold page faults
    and takes exactly `1 + disk.branchCount` steps (`O(1 + B)`), completely independent of
    total cold rows `N` and checkpoint history `C`. -/
theorem lazyOpen_clean_checkpoint_cost (cap : Nat) (faultCost : WalFrame → Nat) (disk : DiskHome)
    (hroot : disk.rootCorrupt = false) (hwalEmpty : disk.walTail = []) :
    (lazyOpenTimed cap faultCost disk).steps = 1 + disk.branchCount ∧
    tailFaultCost faultCost (uncoveredWal disk.coveredWalLsn disk.walTail) = 0 := by
  simp [lazyOpenTimed, hroot, hwalEmpty, sanitizeWalTimed, uncoveredWal, replayUncoveredTimed, tailFaultCost]

/-- Theorem 4: Independence from cold row count `N` and checkpoint history length `C`:
    two valid Homes with equal `branchCount`, `coveredWalLsn`, and `walTail` incur
    identical reopen steps regardless of `coldRoots` size or `checkpointHistory`. -/
theorem lazyOpen_steps_independent_of_cold_rows_and_history
    (cap : Nat) (faultCost : WalFrame → Nat) (d1 d2 : DiskHome)
    (hr1 : d1.rootCorrupt = false) (hr2 : d2.rootCorrupt = false)
    (hb : d1.branchCount = d2.branchCount)
    (hfl : d1.coveredWalLsn = d2.coveredWalLsn)
    (hw : d1.walTail = d2.walTail) :
    (lazyOpenTimed cap faultCost d1).steps = (lazyOpenTimed cap faultCost d2).steps := by
  simp only [lazyOpenTimed, hr1, hr2, hb, hfl, hw, Bool.false_eq_true, ite_false,
    TimeM.bind_steps, TimeM.tick_steps, TimeM.tick_val, TimeM.cost_steps]
  cases (sanitizeWalTimed d2.walTail).val with
  | none => rfl
  | some validWal =>
    simp only [TimeM.bind_steps, TimeM.pure_steps]

theorem hydrateColdPagesTimed_steps :
    ∀ (pages : List ColdPage), (hydrateColdPagesTimed pages).steps = pages.length
  | [] => rfl
  | _ :: rest => by simp [hydrateColdPagesTimed, hydrateColdPagesTimed_steps rest]; omega

theorem applyWalToFullTimed_steps :
    ∀ (acc : List (Nat × ReadResult)) (wal : List WalFrame),
      (applyWalToFullTimed acc wal).steps = wal.length
  | _, [] => rfl
  | acc, f :: rest => by
    simp only [applyWalToFullTimed, TimeM.bind_steps, TimeM.tick_steps, TimeM.tick_val,
      applyWalToFullTimed_steps, List.length_cons]
    omega

/-- Theorem 5 (Baseline contrast): eager full-Home open takes `1 + B + W + N + |uncovered|` steps,
    scaling linearly with total checkpointed cold rows `N = disk.currentColdPages.length`. -/
theorem eagerOpen_steps_linear_in_cold_rows (disk : DiskHome)
    (hroot : disk.rootCorrupt = false) (hclean : allClean disk.walTail = true) :
    (eagerOpenTimed disk).steps =
      1 + disk.branchCount + disk.walTail.length +
      disk.currentColdPages.length +
      (uncoveredWal disk.coveredWalLsn disk.walTail).length := by
  have hsan := allClean_sanitizeWal disk.walTail hclean
  have hval := sanitizeWalTimed_val disk.walTail
  have hsteps := sanitizeWalTimed_clean_steps disk.walTail hclean
  simp only [eagerOpenTimed, hroot, Bool.false_eq_true, ite_false,
    TimeM.bind_steps, TimeM.tick_steps, TimeM.tick_val, TimeM.cost_steps,
    hval, hsan, hsteps, hydrateColdPagesTimed_steps, applyWalToFullTimed_steps, TimeM.pure_steps]
  simp only [DiskHome.currentColdPages]
  omega

end LazyColdReopen

namespace LazyColdReopen.CheckpointIndexAdmission

open SemanticGit.WorkspaceRefPreserved
open SemanticGit.WorkspaceRefPreserved.RecoveredBranchLineage

structure Binding where
  forks : Forks
  firstParent : Nat → Option Nat
  fuel : Nat
  branch : Nat
  author : Nat
  scope : Nat
  sourceCommit : Nat
  fork : Option (Nat × Nat)
  branchScoped : Bool

def commitAllowed (b : Binding) : Bool :=
  b.branch == b.author ||
    match b.fork with
    | none => false
    | some (source, point) =>
      (walk b.forks b.author b.fuel source).1 && forkReaches b.firstParent b.sourceCommit point

def scopeAllowed (b : Binding) : Bool :=
  !b.branchScoped || b.scope == b.branch || b.scope == b.author ||
    (walk b.forks b.scope b.fuel b.branch).1

def bindingAllowed (b : Binding) : Bool := commitAllowed b && scopeAllowed b

/-- The checkpoint header has already bound the branch, commit, version, schema,
    definition and generation before the lineage join. -/
def BindingLineage (b : Binding) : Prop :=
  (b.branch = b.author ∨ ∃ source point, b.fork = some (source, point) ∧
      Reaches b.forks b.author source ∧ OnChain b.firstParent b.sourceCommit point) ∧
  (b.branchScoped = false ∨ b.scope = b.branch ∨ b.scope = b.author ∨
    Reaches b.forks b.scope b.branch)

theorem binding_sound (b : Binding) (admitted : bindingAllowed b = true) : BindingLineage b := by
  simp only [bindingAllowed, Bool.and_eq_true, commitAllowed, scopeAllowed,
    Bool.or_eq_true, beq_iff_eq, Bool.not_eq_true'] at admitted
  refine ⟨?_, ?_⟩
  · rcases admitted.1 with same | inherited
    · exact Or.inl same
    · cases edge : b.fork with
      | none => simp [edge] at inherited
      | some pair =>
        obtain ⟨source, point⟩ := pair
        simp only [edge, Bool.and_eq_true] at inherited
        exact Or.inr ⟨source, point, rfl,
          (walk_sound_and_bounded b.forks b.author b.fuel source).1 inherited.1,
          forkReaches_onChain b.firstParent b.sourceCommit point inherited.2⟩
  · rcases admitted.2 with ((unscoped | same) | author) | inherited
    · exact Or.inl unscoped
    · exact Or.inr (Or.inl same)
    · exact Or.inr (Or.inr (Or.inl author))
    · exact Or.inr (Or.inr (Or.inr
        ((walk_sound_and_bounded b.forks b.scope b.fuel b.branch).1 inherited)))

inductive AdmissionPath where
  | hot | cold | carry

/-- Eager checks region contents after binding. Cold and carry have authenticated
    headers and defer region reads. -/
def admission (b : Binding) (contentOK : Bool) (path : AdmissionPath) : TimeM Bool :=
  if bindingAllowed b then
    match path with
    | .hot => TimeM.tick contentOK
    | .cold | .carry => TimeM.pure true
  else TimeM.pure false

theorem HotColdCarryParity (b : Binding) (contentOK : Bool) :
    (admission b contentOK .cold).val = bindingAllowed b ∧
    (admission b contentOK .carry).val = (admission b contentOK .cold).val ∧
    (admission b contentOK .hot).val = ((admission b contentOK .cold).val && contentOK) ∧
    ((admission b contentOK .cold).val = true → BindingLineage b) := by
  cases join : bindingAllowed b
  · simp [admission, join, TimeM.pure]
  · simp [admission, join, TimeM.pure, TimeM.tick, binding_sound b join]

theorem ColdAndCarryReadNoRegionPages (b : Binding) (contentOK : Bool) :
    (admission b contentOK .cold).steps = 0 ∧ (admission b contentOK .carry).steps = 0 := by
  cases join : bindingAllowed b <;> simp [admission, join, TimeM.pure]

theorem foreign_scope_rejected (b : Binding) (isScoped : b.branchScoped = true)
    (otherBranch : b.scope ≠ b.branch) (otherAuthor : b.scope ≠ b.author)
    (outside : ¬ Reaches b.forks b.scope b.branch) (path : AdmissionPath) (contentOK : Bool) :
    (admission b contentOK path).val = false := by
  have excluded := sibling_or_child_scope_refused b.forks b.scope b.fuel b.branch outside
  simp [admission, bindingAllowed, scopeAllowed, isScoped, otherBranch, otherAuthor, excluded, TimeM.pure]

/-- A sibling or child of a direct fork is outside the fork's two-node chain. -/
theorem sibling_or_child_scope_rejected (b : Binding) (parent : Nat) (isScoped : b.branchScoped = true)
    (otherBranch : b.scope ≠ b.branch) (otherAuthor : b.scope ≠ b.author) (otherParent : b.scope ≠ parent)
    (branchEdge : b.forks b.branch = some (some parent)) (root : b.forks parent = some none)
    (path : AdmissionPath) (contentOK : Bool) : (admission b contentOK path).val = false := by
  apply foreign_scope_rejected b isScoped otherBranch otherAuthor _ path contentOK
  exact direct_fork_cannot_reach_other_scope branchEdge root otherBranch otherParent

theorem forged_retired_scope_rejected (b : Binding) (isScoped : b.branchScoped = true)
    (otherBranch : b.scope ≠ b.branch) (otherAuthor : b.scope ≠ b.author)
    (unlinked : b.forks b.scope = none) (path : AdmissionPath) (contentOK : Bool) :
    (admission b contentOK path).val = false := by
  apply foreign_scope_rejected b isScoped otherBranch otherAuthor _ path contentOK
  exact unlinked_scope_unreachable unlinked

theorem commit_outside_fork_rejected (b : Binding) (foreign : b.branch ≠ b.author)
    (source point : Nat) (atFork : b.fork = some (source, point))
    (later : point < b.sourceCommit) (path : AdmissionPath) (contentOK : Bool) :
    (admission b contentOK path).val = false := by
  have excluded := post_fork_commit_refused b.firstParent later
  simp [admission, bindingAllowed, commitAllowed, foreign, atFork, excluded, TimeM.pure]

/-- Both retired edges contribute to the author walk, and the scope walk
    reaches the second retired branch through the first. -/
theorem retired_intermediate_binding_admitted (b : Binding) (mid : Nat)
    (leafEdge : b.forks b.branch = some (some mid))
    (midEdge : b.forks mid = some (some b.scope))
    (scopeEdge : b.forks b.scope = some (some b.author))
    (authorRoot : b.forks b.author = some none)
    (leafNe : b.branch ≠ b.scope) (midNeScope : mid ≠ b.scope)
    (midNeAuthor : mid ≠ b.author) (scopeNeAuthor : b.scope ≠ b.author)
    (atFork : b.fork = some (mid, b.sourceCommit)) (fuel : b.fuel = 4)
    (path : AdmissionPath) :
    (admission b true path).val = true := by
  have authorReached : (walk b.forks b.author b.fuel mid).1 = true := by
    simp [fuel, walk, midEdge, scopeEdge, authorRoot, midNeAuthor, scopeNeAuthor]
  have scopeReached : (walk b.forks b.scope b.fuel b.branch).1 = true := by
    simp [fuel, walk, leafEdge, midEdge, scopeEdge, leafNe, midNeScope]
  have commitReached : forkReaches b.firstParent b.sourceCommit b.sourceCommit = true := by
    rw [forkReaches]
    simp
  cases path <;> simp [admission, bindingAllowed, commitAllowed, scopeAllowed, atFork,
    authorReached, scopeReached, commitReached, TimeM.tick, TimeM.pure]

structure ReadmissionKey where
  digest : Nat
  position : Nat
  transitions : Nat
  deriving DecidableEq

def reusePreflight (cached : ReadmissionKey) (selected : Option ReadmissionKey) : Bool :=
  match selected with
  | none => false
  | some key => decide (key = cached)

theorem readmission_requires_selected_key (cached : ReadmissionKey) (selected : Option ReadmissionKey) :
    reusePreflight cached selected = true ↔ selected = some cached := by
  cases selected <;> simp [reusePreflight]

theorem equal_cut_different_digest_misses (cached selected : ReadmissionKey)
    (different : cached.digest ≠ selected.digest) :
    reusePreflight cached (some selected) = false := by
  have differentKey : selected ≠ cached := fun equal =>
    different (congrArg ReadmissionKey.digest equal.symm)
  simp [reusePreflight, differentKey]

theorem missing_admission_image_misses (cached : ReadmissionKey) :
    reusePreflight cached none = false := by
  cases hit : reusePreflight cached none
  · rfl
  · cases (readmission_requires_selected_key cached none).mp hit

end LazyColdReopen.CheckpointIndexAdmission
