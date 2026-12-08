/-!
# `SourceAlreadyMergedIsNoop` (Inv 7)

Where each merge into a branch stands is a fold over what made each commit:
a merge or promotion carries its own effects, a revert of the carrier undoes
the merge, and a revert or reapplication of that undo makes a new carrier.
A merge, proposal or promotion consults the undone merges first, and only
then takes a source its target already holds for current: a revert leaves the
merged source in the target's ancestry, so the opposite order would silently
drop an explicit reapplication.

`note` mirrors `MergeOccurrences::note` for one branch, `undoneMatch` the
verified `classify_ancestry`, the first undone merge whose origin is the source head or one of the merge bases,
and `classify` the order every merging caller follows before `decide` answers
`AlreadyCurrent` for an equal head or a source among the merge bases.

proof-mirror: workspaces/worth-query/crates/worth-query-host/src/application_home/home_branch_custody/occurrences.rs:78-98 sha256:eb75e546743aea418fc86b431e1d4ee44131ce7b8c669292f0cdf4e5da71305c
proof-mirror: workspaces/worth-query/crates/worth-query-host/src/application_home/home_branch_custody/occurrences.rs:100-169 sha256:3ef21876853d74ff5fb500a5676553d50496f4245c58213a525ab62298949ddc
proof-mirror: workspaces/worth-query/crates/worth-query-host/src/application_home/branch_catalog/review/occurrence.rs:34-71 sha256:62c94fa226cae5c75d782bd510eab588e863d406a8a8a4180043e588c4df717c
proof-mirror: workspaces/worth-query/crates/worth-query-host/src/application_home/branch_catalog/review/occurrence/ancestry/mod.rs:35-86 sha256:545f9b240bbe836745347738670d058ff93175673157fc26c1a7bc6947985f63
proof-mirror: workspaces/worth-query/crates/worth-query-host/src/application_home/branch_catalog/merge.rs:231-264 sha256:7727386cc616cfaa6263bdf70f508a0dca06121a8a8eb1f9fd052bb81fc6a7bc
proof-mirror: workspaces/worth-query/crates/worth-query-host/src/application_home/branch_catalog/review/proposal.rs:214-228 sha256:ce15fef4035835ddd667e0f7d138d5d2c69cb6695ab76d58bb5f30c77d7f3fe3
proof-mirror: workspaces/worth-query/crates/worth-query-host/src/application_home/branch_catalog/promotion/import.rs:47-56 sha256:56a6718ff25ca28c6949d3cadc29c9a314777a003029df380a2aefe2522df421
proof-mirror: workspaces/worth-query/crates/worth-query-execution/src/domain_computation/primary_graph/product_operation/branch_merge/decision.rs:66-80 sha256:0572ef9807def53efb26a2d0debf2b15f15b884663d929fb3938fc683e22c773
-/

namespace SemanticGit.MergeOccurrence

inductive Kind where
  | merge | cherryPick | revert | promote | reapply
  deriving DecidableEq, Repr

/-- One settled commit of the branch and the commit it came from. -/
structure Made where
  commit : Nat
  kind : Kind
  origin : Nat
  deriving DecidableEq, Repr

inductive Standing where
  | live (carrier : Nat) (reapplied : Bool)
  | undone (undo : Nat)
  deriving DecidableEq, Repr

/-- `HomeMergeOccurrence`. -/
inductive Occurrence where
  | active
  | undone (undoCommit : Nat)
  | reapplied (reapplyCommit : Nat)
  deriving DecidableEq, Repr

/-- The maps of `MergeOccurrences`, for one branch. -/
structure Ledger where
  provenance : Nat → Option Made
  standing : Nat → Option Standing
  /-- The commit carrying a live merge's effects, and the merge. -/
  carriers : Nat → Option Nat
  /-- The revert that undid a merge, and the merge. -/
  undoing : Nat → Option Nat
  /-- Each undone merge, and its undo. -/
  undone : Nat → Option Nat

def put {α : Type} (map : Nat → Option α) (key : Nat) (value : Option α) : Nat → Option α :=
  fun at_ => if at_ = key then value else map at_

def Ledger.empty : Ledger :=
  ⟨fun _ => none, fun _ => none, fun _ => none, fun _ => none, fun _ => none⟩

/-- Whether `precise` names a commit more precisely than history's `read`. -/
def refines : Kind → Kind → Bool
  | .promote, .merge => true
  | .reapply, .revert => true
  | _, _ => false

def Ledger.undo (l : Ledger) (merge undo : Nat) : Ledger :=
  { l with
    standing := put l.standing merge (some (.undone undo))
    undoing := put l.undoing undo (some merge)
    undone := put l.undone merge (some undo) }

def Ledger.restore (l : Ledger) (merge carrier : Nat) (reapplied : Bool) : Ledger :=
  { l with
    standing := put l.standing merge (some (.live carrier reapplied))
    carriers := put l.carriers carrier (some merge)
    undone := put l.undone merge none }

/-- A first record of `made`'s commit. -/
def Ledger.first (l : Ledger) (made : Made) : Ledger :=
  match made.kind with
  | .merge | .promote =>
    { l with
      standing := put l.standing made.commit (some (.live made.commit false))
      carriers := put l.carriers made.commit (some made.commit) }
  | .revert =>
    match l.carriers made.origin with
    | some merge => ({ l with carriers := put l.carriers made.origin none }).undo merge made.commit
    | none =>
      match l.undoing made.origin with
      | some merge =>
        ({ l with undoing := put l.undoing made.origin none }).restore merge made.commit false
      | none => l
  | .reapply =>
    match l.undoing made.origin with
    | some merge =>
      ({ l with undoing := put l.undoing made.origin none }).restore merge made.commit true
    | none => l
  | .cherryPick => l

/-- `MergeOccurrences::note`. -/
def Ledger.note (l : Ledger) (made : Made) : Ledger :=
  match l.provenance made.commit with
  | some held =>
    if refines made.kind held.kind then
      let refined := { l with
        provenance := put l.provenance made.commit (some { held with kind := made.kind }) }
      if made.kind = .reapply then
        match refined.carriers made.commit with
        | some merge =>
          { refined with standing := put refined.standing merge (some (.live made.commit true)) }
        | none => refined
      else refined
    else l
  | none =>
    let folded := l.first made
    { folded with provenance := put folded.provenance made.commit (some made) }

def fold (records : List Made) : Ledger :=
  records.foldl Ledger.note Ledger.empty

/-- `MergeOccurrences::occurrence`. -/
def Ledger.occurrence (l : Ledger) (merge : Nat) : Option Occurrence :=
  match l.standing merge with
  | some (.live carrier true) => some (.reapplied carrier)
  | some (.live _ false) => some .active
  | some (.undone undo) => some (.undone undo)
  | none => none

/-- The undone merges below `bound`, in key order, with their undo. -/
def Ledger.undoneMerges (l : Ledger) (bound : Nat) : List (Made × Nat) :=
  (List.range bound).filterMap fun merge =>
    match l.undone merge, l.provenance merge with
    | some undo, some made => some (made, undo)
    | _, _ => none

/-- `undone_merge`: the undo of the first undone merge whose origin is the
source head or one of the merge bases. -/
def undoneMatch (undone : List (Made × Nat)) (head : Nat) (bases : List Nat) : Option Nat :=
  (undone.find? fun (made, _) => made.origin = head || bases.contains made.origin).map Prod.snd

inductive Outcome where
  | previouslyUndone (undo : Nat)
  | alreadyCurrent
  | proceeds
  deriving DecidableEq, Repr

/-- `refuse_undone_merge` runs before `decide` may answer `AlreadyCurrent`. -/
def classify (undone : Option Nat) (target source : Nat) (bases : List Nat) : Outcome :=
  match undone with
  | some undo => .previouslyUndone undo
  | none => if target = source || bases.contains source then .alreadyCurrent else .proceeds

/-- The order a mutant would use: the ancestor shortcut first. -/
def classifyAncestorFirst (undone : Option Nat) (target source : Nat) (bases : List Nat) :
    Outcome :=
  if target = source || bases.contains source then .alreadyCurrent
  else match undone with
    | some undo => .previouslyUndone undo
    | none => .proceeds

/-- With no undone merge of the source, a source the target already holds
is current, and only such a source. -/
theorem SourceAlreadyMergedIsNoop (target source : Nat) (bases : List Nat) :
    classify none target source bases = .alreadyCurrent ↔
      (target = source ∨ source ∈ bases) := by
  unfold classify
  by_cases h : target = source
  · simp [h]
  · by_cases m : source ∈ bases <;> simp [h, m]

/-- An undone merge of the source is never taken for current, however the
source sits in the target's ancestry. -/
theorem previously_undone_never_noop (undo target source : Nat) (bases : List Nat) :
    classify (some undo) target source bases = .previouslyUndone undo := rfl

/-- Reverting the commit that carries a live merge undoes the merge. -/
theorem revert_of_carrier_undoes (l : Ledger) (commit origin merge : Nat)
    (fresh : l.provenance commit = none) (carried : l.carriers origin = some merge) :
    (l.note ⟨commit, .revert, origin⟩).occurrence merge = some (.undone commit) ∧
      (l.note ⟨commit, .revert, origin⟩).undone merge = some commit ∧
      (l.note ⟨commit, .revert, origin⟩).undoing commit = some merge := by
  simp [Ledger.note, fresh, Ledger.first, carried, Ledger.undo, Ledger.occurrence, put]

/-- Reverting the undo of a merge makes the revert its live carrier again. -/
theorem revert_of_undo_restores (l : Ledger) (commit origin merge : Nat)
    (fresh : l.provenance commit = none) (uncarried : l.carriers origin = none)
    (undid : l.undoing origin = some merge) :
    (l.note ⟨commit, .revert, origin⟩).occurrence merge = some .active ∧
      (l.note ⟨commit, .revert, origin⟩).undone merge = none ∧
      (l.note ⟨commit, .revert, origin⟩).carriers commit = some merge := by
  simp [Ledger.note, fresh, Ledger.first, uncarried, undid, Ledger.restore, Ledger.occurrence,
    put]

/-- Reapplying the undo of a merge makes a reapplied carrier. -/
theorem reapply_of_undo_restores (l : Ledger) (commit origin merge : Nat)
    (fresh : l.provenance commit = none) (undid : l.undoing origin = some merge) :
    (l.note ⟨commit, .reapply, origin⟩).occurrence merge = some (.reapplied commit) ∧
      (l.note ⟨commit, .reapply, origin⟩).undone merge = none ∧
      (l.note ⟨commit, .reapply, origin⟩).carriers commit = some merge := by
  simp [Ledger.note, fresh, Ledger.first, undid, Ledger.restore, Ledger.occurrence, put]

/-- A record naming a commit already recorded, less precisely or otherwise,
changes no merge's standing unless it refines a revert into a reapplication. -/
theorem known_commit_keeps_standing (l : Ledger) (made held : Made)
    (known : l.provenance made.commit = some held) (notReapply : made.kind ≠ .reapply) :
    (l.note made).standing = l.standing ∧ (l.note made).undone = l.undone := by
  unfold Ledger.note
  rw [known]
  by_cases r : refines made.kind held.kind = true
  · simp [r, notReapply]
  · simp [r]

/-- Merge `S` as commit 10, revert it as commit 11: the source is still among
the merge bases, yet merging it again names the undo. -/
def undoneHistory : List Made := [⟨10, .merge, 60⟩, ⟨11, .revert, 10⟩]

theorem undone_merge_is_reachable :
    (fold undoneHistory).occurrence 10 = some (.undone 11) ∧
      undoneMatch ((fold undoneHistory).undoneMerges 16) 60 [60] = some 11 := by
  decide

/-- The precedence keeps an explicit reapplication from being dropped. -/
theorem undone_checked_before_ancestry :
    classify (undoneMatch ((fold undoneHistory).undoneMerges 16) 60 [60]) 12 60 [60] =
      .previouslyUndone 11 := by
  decide

/-- The ancestor-first mutant takes the undone source for current. -/
theorem ancestor_first_drops_reapplication :
    classifyAncestorFirst (undoneMatch ((fold undoneHistory).undoneMerges 16) 60 [60]) 12 60
      [60] = .alreadyCurrent := by
  decide

/-- Reverting the revert restores the merge; reverting again undoes it again. -/
theorem revert_chain_alternates :
    (fold (undoneHistory ++ [⟨12, .revert, 11⟩])).occurrence 10 = some .active ∧
      (fold (undoneHistory ++ [⟨12, .revert, 11⟩, ⟨13, .revert, 12⟩])).occurrence 10 =
        some (.undone 13) ∧
      (fold (undoneHistory ++ [⟨12, .reapply, 11⟩, ⟨13, .revert, 12⟩])).occurrence 10 =
        some (.undone 13) := by
  decide

end SemanticGit.MergeOccurrence
