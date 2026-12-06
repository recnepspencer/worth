/-!
# `ProtectionAtCAS` (Inv 13)

A branch reference moves or ends only under its cell's lock, and there the
rules are judged against the reference as it is at that instant:
`verify_move_permit`, deciding through the verified kernel `verify_move`, binds a decision to the reference's incarnation, its
revision, the move kind, the protection epoch and the revision of the
authority it was decided on. Publication (`replace_expected_permitted`),
retirement (`retire_judged`, `begin_durable_retirement`) and a protection
change (`begin_protection_change`) all judge there. Readmission after a crash
(`restore_readmitted`) replays a recorded movement and never judges again.

proof-mirror: crates/worth-runtime-world/src/branch/reference_cell/protection_gate.rs:110-116 sha256:a94a9ce72410c3fe1ac359b1244f94ccb56ce7877f4b66fa843c7b27ec9bfb96
proof-mirror: crates/worth-runtime-world/src/branch/reference_cell/protection_gate.rs:154-183 sha256:035356a07fabecc5c141893df9d6ffa2c73f243ca9743585b305c6d1b2445e8f
proof-mirror: crates/worth-runtime-world/src/branch/reference_cell/protection_gate.rs:222-268 sha256:9bba2c4d6cf281f8b1581b6fcc8b194003bb3a48581f34ab9252f6293ea424b9
proof-mirror: crates/worth-runtime-world/src/branch/reference_cell/protection_gate/kernel/mod.rs:93-194 sha256:8b09a83f76354a9580100d7cee0731f6b07abdd8fe39d95b72c7abe56cd69918
proof-mirror: crates/worth-runtime-world/src/branch/reference_cell/policy.rs:151-185 sha256:b0b031d494f097cb35c481e6a25aafe171d13d502b83bc2005ad9d0b27b3fe84
proof-mirror: crates/worth-runtime-world/src/branch/reference_cell/policy.rs:287-303 sha256:4c75c0a261f2e2ffacfdfe55b08c3332cec700ebba746f3d84ed5ad719bb658a
proof-mirror: crates/worth-runtime-world/src/branch/reference_cell/navigation.rs:22-66 sha256:caa05d6f7b40b26f6cccd2e7beb69b329b7fb6c943dfecc59ee054dc3be8e262
proof-mirror: crates/worth-runtime-world/src/branch/reference_cell/publication.rs:22-79 sha256:b80263b8ff25ee5047dc4ec33d83087daea92c1b23e37177dd45fd0e27abeaad
proof-mirror: crates/worth-runtime-world/src/branch/reference_cell/retirement.rs:154-189 sha256:044338299957b3919c490b9dc3f3aac09fb2dccc25bca89859aa106a9bb33c4a
proof-mirror: crates/worth-runtime-world/src/branch/reference_cell/retirement.rs:194-222 sha256:5afe36b81980e51ffa25f984cb7b247bb90a57bc747bf47242f365d574c851c0
proof-mirror: crates/worth-runtime-world/src/branch/reference_cell/readmission.rs:1-33 sha256:bdfa59b953ed3568c36f0e6c20d52a430547e1c90618ead687b004937b664142
-/

namespace SemanticGit.ReferenceCell

deriving instance DecidableEq for Except

inductive MoveKind where
  | write | merge | fastForward | retire | administer | navigate
  deriving DecidableEq, Repr

/-- The rules the movement kernel reads. Isolation also implies shared custody. -/
structure Rules where
  forbidDirectWrites : Bool
  forbidDelete : Bool
  requireMergeAbility : Bool
  requireBoundReview : Bool
  requireDistinctApprover : Bool
  shareWorkspace : Bool
  deriving DecidableEq, Repr

def Rules.ofBits (bits : Nat) : Rules :=
  ⟨bits.testBit 0, bits.testBit 1, bits.testBit 2, bits.testBit 3, bits.testBit 4,
    bits.testBit 5 || bits.testBit 6 || bits.testBit 7 || bits.testBit 8⟩

/-- Any rule at all: the branch is shared, never a personal workspace. -/
def Rules.any (rules : Rules) : Bool :=
  rules.forbidDirectWrites || rules.forbidDelete || rules.requireMergeAbility ||
    rules.requireBoundReview || rules.requireDistinctApprover || rules.shareWorkspace

structure Abilities where
  merge : Bool
  boundReview : Bool
  administer : Bool
  distinctApprover : Bool
  deriving DecidableEq, Repr

def Abilities.ofBits (bits : Nat) : Abilities :=
  ⟨bits.testBit 0, bits.testBit 1, bits.testBit 2, bits.testBit 3⟩

/-- What a decision was made for. -/
structure Scope where
  refIncarnation : Nat
  expectedRevision : Nat
  kind : MoveKind
  protectionEpoch : Nat
  authorityRef : Nat
  authEpoch : Nat
  deriving DecidableEq, Repr

structure Decision where
  scope : Scope
  abilities : Abilities
  deriving DecidableEq, Repr

/-- The abilities a move carries: none without a decision. -/
def abilitiesOf : Option Decision → Abilities
  | none => ⟨false, false, false, false⟩
  | some decision => decision.abilities

/-- `MovedReference`: the reference as the gate finds it under its lock. -/
structure Moved where
  refIncarnation : Nat
  revision : Nat
  rules : Rules
  epoch : Nat
  tagged : Bool
  deriving DecidableEq, Repr

inductive Denial where
  | immutableTag | directWriteForbidden | deleteForbidden | mergeAbilityRequired
  | boundReviewRequired | distinctApproverRequired | administerAbilityRequired | navigationForbidden | permitMismatch
  | staleProtectionEpoch | staleAuthority
  deriving DecidableEq, Repr

/-- Whether a decision still names this exact move of this reference. -/
def checkScope (reference : Moved) (kind : MoveKind) (serving : Nat → Option Nat) :
    Option Decision → Except Denial Unit
  | none => .ok ()
  | some decision =>
    let scope := decision.scope
    if scope.refIncarnation ≠ reference.refIncarnation ∨
        scope.expectedRevision ≠ reference.revision ∨ scope.kind ≠ kind then
      .error .permitMismatch
    else if scope.protectionEpoch ≠ reference.epoch then .error .staleProtectionEpoch
    else if serving scope.authorityRef ≠ some scope.authEpoch then .error .staleAuthority
    else .ok ()

/-- Whether the rules admit `kind` with these abilities. -/
def checkRules (rules : Rules) (abilities : Abilities) : MoveKind → Except Denial Unit
  | .write => if rules.forbidDirectWrites then .error .directWriteForbidden else .ok ()
  | .retire => if rules.forbidDelete then .error .deleteForbidden else .ok ()
  | .merge | .fastForward =>
    if (rules.forbidDirectWrites || rules.requireMergeAbility) && !abilities.merge then
      .error .mergeAbilityRequired
    else if rules.requireBoundReview && !abilities.boundReview then .error .boundReviewRequired
    else if rules.requireDistinctApprover && !abilities.distinctApprover then
      .error .distinctApproverRequired
    else .ok ()
  | .administer => if !abilities.administer then .error .administerAbilityRequired else .ok ()
  | .navigate => if rules.any then .error .navigationForbidden else .ok ()

/-- `verify_move_permit`. -/
def verifyMovePermit (reference : Moved) (kind : MoveKind) (decision : Option Decision)
    (serving : Nat → Option Nat) : Except Denial Unit :=
  if reference.tagged then .error .immutableTag
  else match checkScope reference kind serving decision with
    | .error denial => .error denial
    | .ok () =>
      checkRules reference.rules (abilitiesOf decision) kind

/-- One branch reference cell: its head, generation and policy. -/
structure Cell where
  incarnation : Nat
  revision : Nat
  head : Nat
  rules : Rules
  epoch : Nat
  tagged : Bool
  retired : Bool
  deriving DecidableEq, Repr

def Cell.moved (cell : Cell) : Moved :=
  ⟨cell.incarnation, cell.revision, cell.rules, cell.epoch, cell.tagged⟩

inductive CellDenial where
  | retired | expectedHeadMismatch | fastForwardRequired
  | protection (denial : Denial)
  deriving DecidableEq, Repr

/-- `replace_expected_permitted` without a durable permit: compare the
expected head, judge at that instant, then accept only the next generation
whose first parent is the current head. -/
def Cell.publish (cell : Cell) (expected : Nat) (kind : MoveKind) (decision : Option Decision)
    (serving : Nat → Option Nat) (successor mainline : Nat) : Except CellDenial Cell :=
  if cell.retired then .error .retired
  else if expected ≠ cell.revision then .error .expectedHeadMismatch
  else match verifyMovePermit cell.moved kind decision serving with
    | .error denial => .error (.protection denial)
    | .ok () =>
      if mainline ≠ cell.head then .error .fastForwardRequired
      else .ok { cell with revision := cell.revision + 1, head := successor }

/-- `retire_judged` and `begin_durable_retirement`. -/
def Cell.retire (cell : Cell) (decision : Option Decision) (serving : Nat → Option Nat) :
    Except CellDenial Cell :=
  if cell.retired then .error .retired
  else match verifyMovePermit cell.moved .retire decision serving with
    | .error denial => .error (.protection denial)
    | .ok () => .ok { cell with retired := true }

/-- `begin_protection_change`: judged as an administration, then a new epoch. -/
def Cell.protect (cell : Cell) (rules : Rules) (decision : Decision)
    (serving : Nat → Option Nat) : Except CellDenial Cell :=
  if cell.retired then .error .retired
  else match verifyMovePermit cell.moved .administer (some decision) serving with
    | .error denial => .error (.protection denial)
    | .ok () => .ok { cell with rules := rules, epoch := cell.epoch + 1 }

/-- `restore_readmitted`: the recorded movement replayed, never judged. -/
def Cell.readmit (cell : Cell) (before successor mainline : Nat) : Option Cell :=
  if ¬cell.retired ∧ before = cell.revision ∧ mainline = cell.head then
    some { cell with revision := cell.revision + 1, head := successor }
  else none

/-- Every new movement that publishes was admitted by the rules as they stood
at the instant it published. -/
theorem publish_judged_at_linearization (cell next : Cell) (expected : Nat) (kind : MoveKind)
    (decision : Option Decision) (serving : Nat → Option Nat) (successor mainline : Nat)
    (published : cell.publish expected kind decision serving successor mainline = .ok next) :
    verifyMovePermit cell.moved kind decision serving = .ok () ∧ expected = cell.revision := by
  unfold Cell.publish at published
  by_cases r : cell.retired <;> simp [r] at published
  by_cases e : expected = cell.revision <;> simp [e] at published
  cases v : verifyMovePermit cell.moved kind decision serving with
  | error denial => simp [v] at published
  | ok u => exact ⟨rfl, e⟩

/-- Every retirement that takes effect was admitted by the rules at its instant. -/
theorem retire_judged_at_linearization (cell next : Cell) (decision : Option Decision)
    (serving : Nat → Option Nat) (retired : cell.retire decision serving = .ok next) :
    verifyMovePermit cell.moved .retire decision serving = .ok () := by
  unfold Cell.retire at retired
  by_cases r : cell.retired <;> simp [r] at retired
  cases v : verifyMovePermit cell.moved .retire decision serving with
  | error denial => simp [v] at retired
  | ok u => rfl

/-- Judge a navigation at its own CAS. The target has already been admitted
from retained history, and installation occurs under the exclusive permit. -/
def Cell.navigate (cell : Cell) (expected target : Nat) (decision : Option Decision)
    (serving : Nat → Option Nat) : Except CellDenial Cell :=
  if cell.retired then .error .retired
  else if expected != cell.revision then .error .expectedHeadMismatch
  else match verifyMovePermit cell.moved .navigate decision serving with
    | .error denial => .error (.protection denial)
    | .ok () => .ok { cell with revision := cell.revision + 1, head := target }

theorem navigation_judged_at_linearization (cell next : Cell) (expected target : Nat)
    (decision : Option Decision) (serving : Nat → Option Nat)
    (moved : cell.navigate expected target decision serving = .ok next) :
    verifyMovePermit cell.moved .navigate decision serving = .ok () ∧
      expected = cell.revision := by
  by_cases retired : cell.retired <;> simp [Cell.navigate, retired] at moved
  by_cases current : expected = cell.revision <;> simp [current] at moved
  cases verdict : verifyMovePermit cell.moved .navigate decision serving <;> simp [verdict] at moved
  exact ⟨rfl, current⟩

/-- Publication, retirement, and navigation are judged at their CAS. -/
theorem ProtectionAtCAS (cell next : Cell) (decision : Option Decision)
    (serving : Nat → Option Nat) :
    (∀ expected kind successor mainline,
      cell.publish expected kind decision serving successor mainline = .ok next →
        verifyMovePermit cell.moved kind decision serving = .ok ()) ∧
    (cell.retire decision serving = .ok next →
        verifyMovePermit cell.moved .retire decision serving = .ok ()) ∧
    (∀ expected target, cell.navigate expected target decision serving = .ok next →
        verifyMovePermit cell.moved .navigate decision serving = .ok () ∧
          expected = cell.revision) :=
  ⟨fun expected kind successor mainline published =>
      (publish_judged_at_linearization cell next expected kind decision serving successor mainline
        published).1,
    retire_judged_at_linearization cell next decision serving,
    fun expected target => navigation_judged_at_linearization cell next expected target decision serving⟩

/-- A tag never moves and never ends. -/
theorem tag_never_moves (reference : Moved) (kind : MoveKind) (decision : Option Decision)
    (serving : Nat → Option Nat) (tagged : reference.tagged = true) :
    verifyMovePermit reference kind decision serving = .error .immutableTag := by
  simp [verifyMovePermit, tagged]

/-- No decision ends a branch whose rules forbid deleting it. -/
theorem forbid_delete_refuses_every_retirement (reference : Moved) (decision : Option Decision)
    (serving : Nat → Option Nat) (forbids : reference.rules.forbidDelete = true) :
    verifyMovePermit reference .retire decision serving ≠ .ok () := by
  unfold verifyMovePermit
  by_cases t : reference.tagged <;> simp [t]
  cases checkScope reference .retire serving decision <;> simp [checkRules, forbids]

theorem checkRules_merging (rules : Rules) (abilities : Abilities) (kind : MoveKind)
    (merging : kind = .merge ∨ kind = .fastForward)
    (admitted : checkRules rules abilities kind = .ok ()) :
    ((rules.forbidDirectWrites || rules.requireMergeAbility) = true → abilities.merge = true) ∧
      (rules.requireBoundReview = true → abilities.boundReview = true) ∧
      (rules.requireDistinctApprover = true → abilities.distinctApprover = true) := by
  obtain ⟨a, b, c, d, e⟩ := rules
  obtain ⟨m, br, ad, da⟩ := abilities
  rcases merging with rfl | rfl <;> cases a <;> cases b <;> cases c <;> cases d <;> cases e <;>
    cases m <;> cases br <;> cases da <;> simp_all [checkRules]

/-- A protected merge or fast-forward needs the abilities its rules name, and a
move without a decision carries none. -/
theorem merge_needs_its_abilities (reference : Moved) (kind : MoveKind) (decision : Option Decision)
    (serving : Nat → Option Nat) (merging : kind = .merge ∨ kind = .fastForward)
    (admitted : verifyMovePermit reference kind decision serving = .ok ()) :
    ((reference.rules.forbidDirectWrites || reference.rules.requireMergeAbility) = true →
        (abilitiesOf decision).merge = true) ∧
      (reference.rules.requireBoundReview = true → (abilitiesOf decision).boundReview = true) ∧
      (reference.rules.requireDistinctApprover = true →
        (abilitiesOf decision).distinctApprover = true) := by
  unfold verifyMovePermit at admitted
  by_cases t : reference.tagged <;> simp [t] at admitted
  cases s : checkScope reference kind serving decision with
  | error denial => simp [s] at admitted
  | ok u =>
    simp only [s] at admitted
    exact checkRules_merging _ _ kind merging admitted

/-- A protection change voids every decision made under the earlier epoch. -/
theorem protection_change_voids_decisions (cell next : Cell) (rules : Rules) (admin : Decision)
    (serving : Nat → Option Nat) (changed : cell.protect rules admin serving = .ok next)
    (decision : Decision) (kind : MoveKind) (serving' : Nat → Option Nat)
    (forCell : decision.scope.refIncarnation = cell.incarnation)
    (atRevision : decision.scope.expectedRevision = cell.revision)
    (ofKind : decision.scope.kind = kind) (earlier : decision.scope.protectionEpoch = cell.epoch) :
    verifyMovePermit next.moved kind (some decision) serving' = .error .staleProtectionEpoch := by
  unfold Cell.protect at changed
  by_cases r : cell.retired <;> simp [r] at changed
  cases v : verifyMovePermit cell.moved .administer (some admin) serving with
  | error denial => simp [v] at changed
  | ok u =>
    simp only [v, Except.ok.injEq] at changed
    subst changed
    have untagged : cell.tagged = false := by
      cases t : cell.tagged
      · rfl
      · simp [verifyMovePermit, Cell.moved, t] at v
    simp [verifyMovePermit, Cell.moved, untagged, checkScope, forCell, atRevision, ofKind,
      earlier]

/-- A decision made on authority data that has since moved is refused. -/
theorem moved_authority_voids_decision (reference : Moved) (kind : MoveKind) (decision : Decision)
    (serving : Nat → Option Nat) (untagged : reference.tagged = false)
    (forReference : decision.scope.refIncarnation = reference.refIncarnation)
    (atRevision : decision.scope.expectedRevision = reference.revision)
    (ofKind : decision.scope.kind = kind) (current : decision.scope.protectionEpoch = reference.epoch)
    (moved : serving decision.scope.authorityRef ≠ some decision.scope.authEpoch) :
    verifyMovePermit reference kind (some decision) serving = .error .staleAuthority := by
  simp [verifyMovePermit, untagged, checkScope, forReference, atRevision, ofKind, current, moved]

/-- The move a decision was for spends it: the reference is one revision on. -/
theorem decision_spent_by_its_move (cell next : Cell) (kind : MoveKind) (decision : Decision)
    (serving : Nat → Option Nat) (successor mainline : Nat)
    (published : cell.publish cell.revision kind (some decision) serving successor mainline = .ok next)
    (serving' : Nat → Option Nat) :
    verifyMovePermit next.moved kind (some decision) serving' ≠ .ok () := by
  have judged := (publish_judged_at_linearization cell next _ kind _ serving successor mainline
    published).1
  unfold Cell.publish at published
  by_cases r : cell.retired <;> simp [r] at published
  simp only [judged] at published
  by_cases f : mainline = cell.head <;> simp [f] at published
  subst published
  have untagged : cell.tagged = false := by
    cases t : cell.tagged
    · rfl
    · simp [verifyMovePermit, Cell.moved, t] at judged
  have atRevision : decision.scope.expectedRevision = cell.revision := by
    unfold verifyMovePermit at judged
    simp only [Cell.moved, untagged] at judged
    by_cases m : decision.scope.refIncarnation ≠ cell.incarnation ∨
        decision.scope.expectedRevision ≠ cell.revision ∨ decision.scope.kind ≠ kind
    · simp [checkScope, m] at judged
    · simp only [not_or, Ne, Decidable.not_not] at m
      exact m.2.1
  simp [verifyMovePermit, Cell.moved, untagged, checkScope, atRevision]

/-- Readmission consults neither the rules, the epoch nor any authority: a
movement recorded under an approver later revoked is still restored. -/
theorem readmission_never_rejudges (cell : Cell) (rules : Rules) (epoch before successor mainline : Nat) :
    ({ cell with rules := rules, epoch := epoch }).readmit before successor mainline =
      (cell.readmit before successor mainline).map fun next => { next with rules := rules, epoch := epoch } := by
  unfold Cell.readmit
  by_cases h : ¬cell.retired ∧ before = cell.revision ∧ mainline = cell.head <;> simp [h]

/-- Under rules that refuse a direct write, the live move is refused while the
recorded one is readmitted. -/
def writeProtected : Cell := ⟨1, 4, 9, Rules.ofBits 1, 2, false, false⟩

theorem readmitted_fate_survives_revocation :
    writeProtected.publish 4 .write none (fun _ => none) 10 9 =
        .error (.protection .directWriteForbidden) ∧
      writeProtected.readmit 4 10 9 = some { writeProtected with revision := 5, head := 10 } := by
  decide

/-- A reviewed merge onto a branch that forbids direct writes and requires a
bound review publishes; the same move without the review does not. -/
def reviewProtected : Cell := ⟨1, 4, 9, Rules.ofBits 9, 2, false, false⟩

def mergeScope : Scope := ⟨1, 4, .merge, 2, 0, 7⟩

def servingAuthority (authority : Nat) : Option Nat := if authority = 0 then some 7 else none

theorem reviewed_merge_publishes :
    reviewProtected.publish 4 .merge (some ⟨mergeScope, Abilities.ofBits 3⟩) servingAuthority 10 9 =
        .ok { reviewProtected with revision := 5, head := 10 } ∧
      reviewProtected.publish 4 .merge (some ⟨mergeScope, Abilities.ofBits 1⟩) servingAuthority 10
          9 = .error (.protection .boundReviewRequired) := by
  decide

/-- Dual control: a branch that requires a distinct approver refuses a reviewed
merge its proposer approved, and admits the same merge approved by another. -/
def dualControlled : Cell := ⟨1, 4, 9, Rules.ofBits 25, 2, false, false⟩

theorem self_approved_merge_is_refused :
    dualControlled.publish 4 .merge (some ⟨mergeScope, Abilities.ofBits 3⟩) servingAuthority 10
        9 = .error (.protection .distinctApproverRequired) ∧
      dualControlled.publish 4 .merge (some ⟨mergeScope, Abilities.ofBits 11⟩) servingAuthority 10
          9 = .ok { dualControlled with revision := 5, head := 10 } := by
  decide

/-- For a live, correctly scoped navigation decision, the CAS policy admits
exactly personal custody with an empty rule set. Personal custody is the
classification of the complete rule set, including explicit sharing. -/
theorem navigation_at_cas (reference : Moved) (decision : Option Decision)
    (serving : Nat → Option Nat) (untagged : reference.tagged = false)
    (scope : checkScope reference .navigate serving decision = .ok ()) :
    verifyMovePermit reference .navigate decision serving = .ok () ↔
      reference.rules.any = false ∧ reference.rules = Rules.ofBits 0 := by
  simp only [verifyMovePermit, untagged, Bool.false_eq_true, ite_false, scope]
  cases reference.rules with
  | mk a b c d e f =>
    cases a <;> cases b <;> cases c <;> cases d <;> cases e <;> cases f <;>
      simp [checkRules, Rules.any, Rules.ofBits]

/-- No decision moves a protected or shared reference by navigation: undo and
redo exist only on a personal workspace with no rules at all. -/
theorem navigation_refused_on_any_rule (reference : Moved) (decision : Option Decision)
    (serving : Nat → Option Nat) (shared : reference.rules.any = true) :
    verifyMovePermit reference .navigate decision serving ≠ .ok () := by
  unfold verifyMovePermit
  by_cases t : reference.tagged <;> simp [t]
  cases checkScope reference .navigate serving decision <;> simp [checkRules, shared]

end SemanticGit.ReferenceCell
