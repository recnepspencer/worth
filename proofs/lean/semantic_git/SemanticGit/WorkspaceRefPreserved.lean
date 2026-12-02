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
proof-mirror: crates/worth-runtime-world/src/lifecycle/owner/branch_service/root_adoption.rs:125-174 sha256:fb3528bff7edf09a7cb0530e560c21ab3264aa0557ecf35508ee8eb7304744ce
proof-mirror: crates/worth-runtime-world/src/history/dag/first_parent.rs:62-145 sha256:3bb6ca93141514181fb07d9d8eebe68726b8fbf3967ca026fbd70ac357983905
proof-mirror: crates/worth-merge-algebra/src/custody_gate.rs:78-96 sha256:a615365738967377121bf002eef76f9f8e43ecca8b3e3b16b02fae690a3cfa25
proof-mirror: workspaces/worth-query/crates/worth-query-execution/src/domain_computation/primary_graph/product_operation/branches/expected_source/fast_forward.rs:34-93 sha256:c39b9ab313031d27aa80f30799f74a3d228cf08fd8f1e0183ad533967a21f8aa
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
