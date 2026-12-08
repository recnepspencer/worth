import SemanticGit.PlatformCustodySoundness

/-!
# `WorkspaceRefPreserved` (Inv 16)

The serving product reference moves in two ways only. A commit published on
it names the current head as its first parent, and adopting another branch as
the root compares the expected root (`RootReplaced` otherwise) and admits the
candidate only when the root's head lies on the candidate's first-parent chain,
or the candidate is a fork sharing that very commit. Adoption hands the root's
protection on and leaves the replaced branch, with its head, in place. So
every head the reference ever held stays on its current head's first-parent
chain: undoing a gesture never rewinds the reference, the replaced history
stays reachable, and a commit that sent an external effect never leaves the
chain. Reverting such a commit is a forward commit the custody gate refuses
(`ExternalEffectCannotRewind`), and because each verdict reads only durable
history, the same holds after reopening.

proof-mirror: crates/worth-runtime-world/src/lifecycle/owner/branch_service/root_adoption.rs:78-100 sha256:ff8616ab8d451cb6063366e8c9b56243be3199a55fe75d90deaf8bfe4c0a195b
proof-mirror: crates/worth-runtime-world/src/lifecycle/owner/branch_service/root_adoption.rs:125-220 sha256:9bf627296270aeedf93c6c9ed545f4bbd331e888a6b80423077660e2c5413483
proof-mirror: crates/worth-runtime-world-history-dag/src/dag/first_parent.rs:62-145 sha256:3bb6ca93141514181fb07d9d8eebe68726b8fbf3967ca026fbd70ac357983905
proof-mirror: crates/worth-merge-algebra/src/custody_gate.rs:78-96 sha256:a615365738967377121bf002eef76f9f8e43ecca8b3e3b16b02fae690a3cfa25
proof-mirror: workspaces/worth-query/crates/worth-query-execution/src/domain_computation/primary_graph/product_operation/branches/expected_source/fast_forward.rs:34-86 sha256:fcd72c30862d3a130da6c7ec4ec6997f7760aa3fa0717a8dcb7da7d7a228602f
-/

namespace SemanticGit.WorkspaceRefPreserved

open SemanticGit.PlatformCustodySoundness (checkEffectRewind)

/-- `ancestor` lies on `commit`'s first-parent chain, `commit` included. -/
inductive OnChain (firstParent : Nat → Option Nat) (ancestor : Nat) : Nat → Prop where
  | here : OnChain firstParent ancestor ancestor
  | parent {commit parent : Nat} : firstParent commit = some parent →
      OnChain firstParent ancestor parent → OnChain firstParent ancestor commit

theorem OnChain.trans {firstParent : Nat → Option Nat} {a b c : Nat}
    (lower : OnChain firstParent a b) (upper : OnChain firstParent b c) : OnChain firstParent a c := by
  induction upper with
  | here => exact lower
  | parent edge _ ih => exact .parent edge ih

/-- The first-parent walk from `commit`, within its budget. -/
def reaches (firstParent : Nat → Option Nat) (target : Nat) : Nat → Nat → Bool
  | 0, _ => false
  | fuel + 1, commit =>
    commit = target ||
      match firstParent commit with
      | some parent => reaches firstParent target fuel parent
      | none => false

theorem reaches_onChain (firstParent : Nat → Option Nat) (target fuel commit : Nat)
    (found : reaches firstParent target fuel commit = true) : OnChain firstParent target commit := by
  induction fuel generalizing commit with
  | zero => simp [reaches] at found
  | succ fuel ih =>
    simp only [reaches, Bool.or_eq_true, decide_eq_true_eq] at found
    rcases found with same | further
    · subst same; exact .here
    · split at further
      · rename_i parent edge
        exact .parent edge (ih parent further)
      · cases further

/-!
The native checkpoint reader admits an inherited commit by following
strictly decreasing first-parent edges from the immutable fork point.

proof-mirror: crates/worth-relational-branch/src/runtime/state/subsystems/history_recovery_lineage.rs:79-104 sha256:fc6b249baef474bb95bbb0283c6ee6cdb89bf8909271f64c5412e9b0303e717b
proof-mirror: crates/worth-relational-branch/src/runtime/state/subsystems/history_recovery_lineage.rs:138-264 sha256:54a3a7b925769a17f326182b29e08b1b9b0a2c8effe3874a20c372950f0c7306
proof-mirror: crates/worth-relational-branch/src/runtime/state/subsystems/history_recovery_lineage/fork_walk_step.rs:5-25 sha256:f311600bde60c1a0dbcf17ffe7e842c12641c4f479c463d273f536bc0abb9a88
-/

def forkReaches (firstParent : Nat → Option Nat) (target current : Nat) : Bool :=
  if target < current then
    match firstParent current with
    | some parent => if parent < current then forkReaches firstParent target parent else false
    | none => false
  else current == target
termination_by current

theorem forkReaches_onChain (firstParent : Nat → Option Nat) (target current : Nat)
    (found : forkReaches firstParent target current = true) :
    OnChain firstParent target current := by
  rw [forkReaches] at found
  split at found
  · split at found
    · rename_i parent edge
      split at found
      · exact .parent edge (forkReaches_onChain firstParent target parent found)
      · simp at found
    · simp at found
  · have same : current = target := by simpa using found
    subst same
    exact .here
termination_by current

/-- `FastForwardRelation`. -/
inductive Relation where
  | alreadyCurrent | fastForward | notFirstParent
  deriving DecidableEq, Repr

def relation (firstParent : Nat → Option Nat) (fuel expected candidate : Nat) : Relation :=
  if expected = candidate then .alreadyCurrent
  else if reaches firstParent expected fuel candidate then .fastForward
  else .notFirstParent

/-- The Home's references: the serving root, each branch's head and which
branches are forks sharing another's commit. -/
structure Home where
  root : Nat
  head : Nat → Nat
  firstParent : Nat → Option Nat
  forkOf : Nat → Nat → Bool

inductive Denial where
  | rootReplaced
  | candidateSourceMismatch
  | custody (verdict : SemanticGit.PlatformCustodySoundness.Verdict)
  deriving DecidableEq, Repr

/-- Whether the root may move to `candidate`: along first parents only, or to
a fork sharing the root's commit. -/
def Home.admits (home : Home) (fuel expected candidate : Nat) : Bool :=
  match relation home.firstParent fuel (home.head expected) (home.head candidate) with
  | .fastForward => true
  | .alreadyCurrent => home.forkOf candidate expected
  | .notFirstParent => false

/-- `adopt_product_root`. -/
def Home.adopt (home : Home) (fuel expected candidate : Nat) : Except Denial Home :=
  if home.root ≠ expected then .error .rootReplaced
  else if home.admits fuel expected candidate then .ok { home with root := candidate }
  else .error .candidateSourceMismatch

theorem relation_onChain (firstParent : Nat → Option Nat) (fuel expected candidate : Nat)
    (moving : relation firstParent fuel expected candidate ≠ .notFirstParent) :
    OnChain firstParent expected candidate := by
  unfold relation at moving
  by_cases same : expected = candidate
  · rw [same]; exact .here
  · by_cases found : reaches firstParent expected fuel candidate = true
    · exact reaches_onChain _ _ _ _ found
    · simp [same, found] at moving

theorem admits_onChain (home : Home) (fuel expected candidate : Nat)
    (admitted : home.admits fuel expected candidate = true) :
    OnChain home.firstParent (home.head expected) (home.head candidate) := by
  apply relation_onChain home.firstParent fuel
  intro notFirst
  simp [Home.admits, notFirst] at admitted

def put (map : Nat → Nat) (key value : Nat) : Nat → Nat :=
  fun at_ => if at_ = key then value else map at_

/-- A commit published on the root: its first parent is the head. -/
def Home.publish (home : Home) (commit : Nat) : Home :=
  if home.firstParent commit = some (home.head home.root) then
    { home with head := put home.head home.root commit }
  else home

/-- A revert is a forward commit, refused when the reverted commit sent an
external effect. -/
def Home.revert (home : Home) (commit : Nat) (sentExternalEffect : Bool) : Except Denial Home :=
  match checkEffectRewind true sentExternalEffect with
  | .admitted => .ok (home.publish commit)
  | verdict => .error (.custody verdict)

def Home.current (home : Home) : Nat := home.head home.root

theorem adopt_keeps_chain (home next : Home) (fuel expected candidate : Nat)
    (adopted : home.adopt fuel expected candidate = .ok next) :
    OnChain home.firstParent home.current next.current ∧ next.head = home.head ∧
      next.firstParent = home.firstParent ∧ home.root = expected := by
  unfold Home.adopt at adopted
  by_cases replaced : home.root = expected
  · by_cases admitted : home.admits fuel expected candidate = true
    · simp only [replaced, ne_eq, not_true_eq_false, ite_false, admitted, ite_true,
        Except.ok.injEq] at adopted
      subst adopted
      refine ⟨?_, rfl, rfl, replaced⟩
      simp only [Home.current]
      rw [replaced]
      exact admits_onChain home fuel expected candidate admitted
    · simp [replaced, admitted] at adopted
  · simp [replaced] at adopted

theorem publish_keeps_chain (home : Home) (commit : Nat) :
    OnChain home.firstParent home.current (home.publish commit).current ∧
      (home.publish commit).firstParent = home.firstParent ∧
      (home.publish commit).root = home.root := by
  unfold Home.publish
  split
  · rename_i edge
    refine ⟨?_, rfl, rfl⟩
    simp only [Home.current, put, ite_true]
    exact .parent edge .here
  · exact ⟨.here, rfl, rfl⟩

inductive Op where
  | adopt (fuel expected candidate : Nat)
  | publish (commit : Nat)
  | revert (commit : Nat) (sentExternalEffect : Bool)

def Home.step (home : Home) : Op → Home
  | .adopt fuel expected candidate =>
    match home.adopt fuel expected candidate with
    | .ok next => next
    | .error _ => home
  | .publish commit => home.publish commit
  | .revert commit sent =>
    match home.revert commit sent with
    | .ok next => next
    | .error _ => home

theorem step_keeps_chain (home : Home) (op : Op) :
    OnChain home.firstParent home.current (home.step op).current ∧
      (home.step op).firstParent = home.firstParent := by
  cases op with
  | adopt fuel expected candidate =>
    simp only [Home.step]
    split
    · rename_i next adopted
      have := adopt_keeps_chain home next fuel expected candidate adopted
      exact ⟨this.1, this.2.2.1⟩
    · exact ⟨.here, rfl⟩
  | publish commit => exact ⟨(publish_keeps_chain home commit).1, (publish_keeps_chain home commit).2.1⟩
  | revert commit sent =>
    simp only [Home.step]
    split
    · rename_i next reverted
      unfold Home.revert at reverted
      split at reverted
      · cases reverted
        exact ⟨(publish_keeps_chain home commit).1, (publish_keeps_chain home commit).2.1⟩
      · cases reverted
    · exact ⟨.here, rfl⟩

/-- Over any history of adoptions, publications and reverts, every head the
reference held stays on its current head's first-parent chain: nothing is
rewound, and the replaced history stays reachable. -/
theorem WorkspaceRefPreserved (home : Home) (ops : List Op) :
    OnChain home.firstParent home.current (ops.foldl Home.step home).current ∧
      (ops.foldl Home.step home).firstParent = home.firstParent := by
  induction ops generalizing home with
  | nil => exact ⟨.here, rfl⟩
  | cons op rest ih =>
    simp only [List.foldl_cons]
    have one := step_keeps_chain home op
    have more := ih (home.step op)
    rw [one.2] at more
    exact ⟨one.1.trans more.1, more.2⟩

/-- A commit that sent an external effect, once on the reference's chain,
never leaves it. -/
theorem ExternalEffectCannotRewind (home : Home) (ops : List Op) (effect : Nat)
    (onChain : OnChain home.firstParent effect home.current) :
    OnChain home.firstParent effect (ops.foldl Home.step home).current :=
  onChain.trans (WorkspaceRefPreserved home ops).1

/-- Reverting the commit that sent the effect is refused. -/
theorem revert_of_sent_effect_refused (home : Home) (commit : Nat) :
    home.revert commit true =
      .error (.custody SemanticGit.PlatformCustodySoundness.Verdict.externalEffectCannotRewind) := rfl

/-- A stale expected root is refused, whatever the candidate. -/
theorem stale_expected_root_refused (home : Home) (fuel expected candidate : Nat)
    (moved : home.root ≠ expected) :
    home.adopt fuel expected candidate = .error .rootReplaced := by
  simp [Home.adopt, moved]

/-- Adoption leaves every branch's head, the replaced root's included. -/
theorem replaced_branch_is_kept (home next : Home) (fuel expected candidate : Nat)
    (adopted : home.adopt fuel expected candidate = .ok next) : next.head = home.head :=
  (adopt_keeps_chain home next fuel expected candidate adopted).2.1

/-- Root `0` at commit `10`; a gesture branch `1` at `11` whose first parent
is `10`; a branch `2` at the merge `12 = merge(13, 10)` that reaches `10` only
through its second parent. -/
def gestures : Home :=
  ⟨0, fun branch => if branch = 0 then 10 else if branch = 1 then 11 else 12,
    fun commit => if commit = 11 then some 10 else if commit = 12 then some 13 else none,
    fun _ _ => false⟩

def outcome : Except Denial Home → Option Nat
  | .ok home => some home.root
  | .error _ => none

theorem gesture_adopts_and_second_parent_does_not :
    outcome (gestures.adopt 8 0 1) = some 1 ∧ outcome (gestures.adopt 8 0 2) = none ∧
      outcome (gestures.adopt 8 1 1) = none := by
  decide

end SemanticGit.WorkspaceRefPreserved

namespace SemanticGit.WorkspaceRefPreserved.Personal

/-!
The settled projection of a personal workspace. Retained redo tips are
branch-owned Store roots. Other Store roots and unacknowledged journal
intermediates are outside this projection. An admitted undo projects the
target already checked by the first-parent and external-effect gates.

proof-mirror: workspaces/worth-query/crates/worth-query-host/src/application_home/branch_catalog/workspace_step/labels.rs:12-49 sha256:1ffac520cdee047510f3b0781ce960e446e5c5092ebf290d84e080a2f1b175eb
proof-mirror: workspaces/worth-query/crates/worth-query-host/src/application_home/branch_catalog/workspace_step.rs:139-253 sha256:7c287f7d9e34fd0dcb82079deea9638d7594b5faf034a816e12e31c46a3e7d23
proof-mirror: workspaces/worth-query/crates/worth-query-host/src/application_home/branch_catalog/workspace_step.rs:314-344 sha256:9cd52483dd9630bbfb97b2a3c72a0188fb1d2e02c9110a5389cfa5a77d6e799f
proof-mirror: workspaces/worth-query/crates/worth-query-host/src/application_home/home_branch_custody/undo_history.rs:176-209 sha256:de6c0c10d35eb459f181d99ea0c28163bc4471e025031c385f5b99091cd91cd0
proof-mirror: workspaces/worth-query/crates/worth-query-host/src/application_home/home_branch_custody/catalog.rs:178-218 sha256:175cee7641bf1052a62f5b01ff5d0214a7e7d04a061385a38e2870962745ffa1
proof-mirror: workspaces/worth-query/crates/worth-query-host/src/application_home/opening/redo_custody.rs:1-57 sha256:c40bd773440da3c043f6bd76ea90457cf335bcf55f5f4f55f68d8a5ddad47dd8
proof-mirror: workspaces/worth-query/crates/worth-query-host/src/application_home/preview/adoption/named.rs:109-135 sha256:ca2fb71b082ee18e78734b86b80c533ffe27c0f5c8660153b25ee6ca94f86891
proof-mirror: crates/worth-runtime-world/src/lifecycle/owner/branch_service/navigation.rs:186-243 sha256:0a18b32ae14e78e48f90eee8af33713920cb4a48732f6e4fa6cd327662495e57
-/

structure Ref where
  head : Nat
  generation : Nat
  redoTip : Option Nat
  storePin : Option Nat

inductive Step where
  | write (successor : Nat)
  | undo (expected target : Nat)
  | redo (expected target : Nat)
  | externalEffectBarrier
  | crashAndReopen

def Ref.advance (r : Ref) (target : Nat) (tip pin : Option Nat) : Ref :=
  { head := target, generation := r.generation + 1, redoTip := tip, storePin := pin }

/-- Readmission removes a pin when the selected head has reached or passed it.
The admitted personal first-parent lineage supplies the retained tip. -/
def Ref.reopen (r : Ref) : Ref :=
  match r.redoTip with
  | some tip => if r.head < tip then r else { r with redoTip := none, storePin := none }
  | none => r

def Ref.step (r : Ref) : Step → Ref
  | .write successor => r.advance successor none none
  | .undo expected target =>
    if expected = r.generation ∧ target < r.head then
      match r.redoTip with
      | none => r.advance target (some r.head) (some r.head)
      | some tip => r.advance target (some tip) r.storePin
    else r
  | .redo expected target =>
    if expected = r.generation then
      match r.redoTip with
      | none => r
      | some tip =>
        if r.head < target ∧ target ≤ tip then
          if target = tip then r.advance target none none
          else r.advance target (some tip) r.storePin
        else r
    else r
  | .externalEffectBarrier => r
  | .crashAndReopen => r.reopen

def Ref.PinSafe (r : Ref) : Prop :=
  r.storePin = r.redoTip ∧ ∀ tip, r.redoTip = some tip → r.head < tip

theorem step_pin_safe (r : Ref) (op : Step) (safe : r.PinSafe) :
    (r.step op).PinSafe := by
  cases op with
  | write target => simp [Ref.step, Ref.advance, Ref.PinSafe]
  | externalEffectBarrier => exact safe
  | crashAndReopen =>
    cases h : r.redoTip with
    | none => simpa [Ref.step, Ref.reopen, h] using safe
    | some tip => simpa [Ref.step, Ref.reopen, h, safe.2 tip h] using safe
  | undo expected target =>
    simp only [Ref.step]
    split
    · rename_i admitted
      cases h : r.redoTip with
      | none => simpa [Ref.advance, Ref.PinSafe, h] using admitted.2
      | some tip =>
        simpa [Ref.advance, Ref.PinSafe, h] using And.intro (safe.1.trans h) (Nat.lt_trans admitted.2 (safe.2 tip h))
    · exact safe
  | redo expected target =>
    simp only [Ref.step]
    split
    · cases h : r.redoTip with
      | none => simpa [h] using safe
      | some tip =>
        change (if r.head < target ∧ target ≤ tip then
          if target = tip then r.advance target none none
          else r.advance target (some tip) r.storePin else r).PinSafe
        split
        · rename_i admitted
          by_cases reached : target = tip
          · simp [Ref.advance, Ref.PinSafe, reached]
          · have less : target < tip := Nat.lt_of_le_of_ne admitted.2 reached
            simpa [Ref.advance, Ref.PinSafe, reached] using And.intro (safe.1.trans h) less
        · exact safe
    · exact safe

theorem RedoTipPinSafety (r : Ref) (ops : List Step) (safe : r.PinSafe) :
    (ops.foldl Ref.step r).PinSafe := by
  induction ops generalizing r with
  | nil => exact safe
  | cons op rest ih => exact ih (r.step op) (step_pin_safe r op safe)

theorem write_releases_pin (r : Ref) (target : Nat) :
    (r.step (.write target)).storePin = none := rfl

theorem redo_to_tip_releases_pin (r : Ref) (tip : Nat) (held : r.redoTip = some tip)
    (ahead : r.head < tip) : (r.step (.redo r.generation tip)).storePin = none := by
  simp [Ref.step, Ref.advance, held, ahead]

theorem reopen_releases_redundant_pin (r : Ref) (tip : Nat)
    (recorded : r.redoTip = some tip) (reached : tip ≤ r.head) :
    (r.step .crashAndReopen).storePin = none := by
  simp [Ref.step, Ref.reopen, recorded, Nat.not_lt_of_ge reached]

theorem step_generation (r : Ref) (op : Step) :
    r.generation ≤ (r.step op).generation := by
  cases op with
  | write target => simp [Ref.step, Ref.advance]
  | externalEffectBarrier => exact Nat.le_refl _
  | crashAndReopen =>
    cases h : r.redoTip with
    | none => simp [Ref.step, Ref.reopen, h]
    | some tip =>
      by_cases retained : r.head < tip <;> simp [Ref.step, Ref.reopen, h, retained]
  | undo expected target =>
    by_cases admitted : expected = r.generation ∧ target < r.head
    · cases h : r.redoTip <;> simp [Ref.step, Ref.advance, admitted, h]
    · simp [Ref.step, admitted]
  | redo expected target =>
    by_cases current : expected = r.generation
    · cases h : r.redoTip with
      | none => simp [Ref.step, current, h]
      | some tip =>
        simp only [Ref.step, current, ite_true, h]
        split
        · split <;> simp [Ref.advance]
        · exact Nat.le_refl _
    · simp [Ref.step, current]

theorem WorkspaceRefPreserved (r : Ref) (ops : List Step) :
    r.generation ≤ (ops.foldl Ref.step r).generation := by
  induction ops generalizing r with
  | nil => exact Nat.le_refl _
  | cons op rest ih => exact Nat.le_trans (step_generation r op) (ih (r.step op))

end SemanticGit.WorkspaceRefPreserved.Personal

namespace SemanticGit.WorkspaceRefPreserved.RecoveredBranchLineage

/-- Missing branch, known root, or known branch with an exact parent. -/
abbrev Forks := Nat → Option (Option Nat)

inductive Reaches (forks : Forks) (target : Nat) : Nat → Prop where
  | here {parent} : forks target = some parent → Reaches forks target target
  | hop {current parent} : forks current = some (some parent) →
      Reaches forks target parent → Reaches forks target current

/-- One unit per examined node. A name without a known node ends the walk. -/
def walk (forks : Forks) (target : Nat) : Nat → Nat → Bool × Nat
  | 0, _ => (false, 0)
  | fuel + 1, current =>
    match forks current with
    | none => (false, 1)
    | some parent =>
      if current = target then (true, 1)
      else match parent with
        | none => (false, 1)
        | some next =>
          let result := walk forks target fuel next
          (result.1, result.2 + 1)

theorem walk_sound_and_bounded (forks : Forks) (target fuel current : Nat) :
    ((walk forks target fuel current).1 = true → Reaches forks target current) ∧
      (walk forks target fuel current).2 ≤ fuel := by
  induction fuel generalizing current with
  | zero => simp [walk]
  | succ fuel ih =>
    cases edge : forks current with
    | none => simp [walk, edge]
    | some parent =>
      by_cases same : current = target
      · subst current
        simp [walk, edge, Reaches.here edge]
      · cases parent with
        | none => simp [walk, edge, same]
        | some next =>
          have nextResult := ih next
          simpa [walk, edge, same] using
            And.intro (fun accepted => Reaches.hop edge (nextResult.1 accepted)) nextResult.2

/-- A bound on the number of nodes examined along a terminating fork path. -/
inductive ForkDepth (forks : Forks) (target : Nat) : Nat → Nat → Prop where
  | missing {current} : forks current = none → ForkDepth forks target current 1
  | reached {parent} : forks target = some parent → ForkDepth forks target target 1
  | root {current} : forks current = some none → ForkDepth forks target current 1
  | hop {current parent depth} :
      forks current = some (some parent) → ForkDepth forks target parent depth →
        ForkDepth forks target current (depth + 1)

theorem work_le_fork_depth {forks : Forks} {target current depth : Nat}
    (path : ForkDepth forks target current depth) (fuel : Nat) :
    (walk forks target fuel current).2 ≤ depth := by
  induction path generalizing fuel with
  | missing absent => cases fuel <;> simp [walk, absent]
  | reached known => cases fuel <;> simp [walk, known]
  | root known =>
    cases fuel with
    | zero => simp [walk]
    | succ fuel =>
      simp only [walk, known]
      split <;> decide
  | hop edge suffix ih =>
    cases fuel with
    | zero => simp [walk]
    | succ fuel =>
      rename_i current parent depth
      by_cases same : current = target
      · simpa only [walk, edge, ite_eq_left same] using (show 1 ≤ depth + 1 by omega)
      · simpa [walk, edge, same] using Nat.add_le_add_right (ih fuel) 1

theorem missing_name_refused (forks : Forks) (target fuel current : Nat)
    (missing : forks current = none) :
    (walk forks target fuel current).1 = false := by
  cases fuel <;> simp [walk, missing]

theorem retired_intermediates_reached (forks : Forks) {leaf mid grandmid main : Nat}
    (leafEdge : forks leaf = some (some mid))
    (midEdge : forks mid = some (some grandmid))
    (grandmidEdge : forks grandmid = some (some main))
    (root : forks main = some none)
    (leafNe : leaf ≠ main) (midNe : mid ≠ main) (grandmidNe : grandmid ≠ main) :
    walk forks main 4 leaf = (true, 4) := by
  simp [walk, leafEdge, midEdge, grandmidEdge, root, leafNe, midNe, grandmidNe]

theorem sibling_or_child_scope_refused (forks : Forks) (target fuel branch : Nat)
    (outside : ¬ Reaches forks target branch) :
    (walk forks target fuel branch).1 = false := by
  cases verdict : (walk forks target fuel branch).1
  · rfl
  · exact False.elim (outside ((walk_sound_and_bounded forks target fuel branch).1 verdict))

theorem unlinked_scope_unreachable {forks : Forks} {target current : Nat}
    (unlinked : forks target = none) (reaches : Reaches forks target current) : False := by
  induction reaches with
  | here known => simp [unlinked] at known
  | hop _ _ ih => exact ih

theorem direct_fork_cannot_reach_other_scope {forks : Forks} {branch parent scope : Nat}
    (edge : forks branch = some (some parent)) (root : forks parent = some none)
    (otherBranch : scope ≠ branch) (otherParent : scope ≠ parent)
    (reaches : Reaches forks scope branch) : False := by
  cases reaches with
  | here _ => exact otherBranch rfl
  | hop actual suffix =>
    rename_i next
    have same : next = parent := by simpa [edge] using actual.symm
    subst next
    cases suffix with
    | here _ => exact otherParent rfl
    | hop impossible _ => simp [root] at impossible

theorem post_fork_commit_refused (firstParent : Nat → Option Nat) {fork target : Nat}
    (later : fork < target) : forkReaches firstParent target fork = false := by
  rw [forkReaches]
  simp [Nat.not_lt_of_ge (Nat.le_of_lt later), Nat.ne_of_lt later]

end SemanticGit.WorkspaceRefPreserved.RecoveredBranchLineage
