/- Assumptions & Code-Path Map
System guarantee: an accepted movement cannot alter authored cells or outgoing
edges of a class frozen on either side, including departures and arrivals.
Modeled Rust paths:
  crates/worth-relational/src/commit/seal.rs calls Tx::check_frozen after
  settlement and merge readmission for actions, merges, cherry-picks and reverts.
  crates/worth-home/src/merge_gate.rs::Home::admit_on_head checks fast-forwards.
  crates/worth-home/src/merge_preview.rs::Home::reviewed uses the same predicate
  on observable changes in a forward or settled three-way preview.
  crates/worth-relational/src/commit/frozen.rs::Schema::check_classes_frozen
  folds changes by root. An effective difference is a pair of unequal optional
  cells. Grouping by disjunction is equivalent to requiring every cell to pass.
  crates/worth-query-settle/src/kernel/frozen.rs::member_guard decides both states.
Assumptions:
  The via forest is acyclic (crates/worth-schema/src/disclosure.rs::CoDisclosure::validate).
  The tracked walk in crates/worth-relational/src/constraints/disclosure.rs::class_root
  finds the unique via on each side. Member includes each ancestor depth.
  The parent function normalizes disclosed_with edges and inverse owned_by
  edges. The combined paths are acyclic and single-parent as checked by
  crates/worth-relational/src/schema/disclosure.rs::validate_freezes.
  Projected models the disclosed_with portion of those paths only.
  The authored change set includes placement and outgoing edges, including
  payload-only edits resolved by crates/worth-relational/src/commit/identified.rs::row_edge.
  Persistent names are content. A field slot includes the entity name holder
  (NameHolders) and an outgoing slot includes the source's edge name holder
  (EdgeNames). The representation distinguishes an absent edge, an unnamed
  edge and each named edge. Birth, retirement, preserve and split change a
  holder index even when no ordinary field or edge changes. The digest-keyed
  lineage record is redundant for that decision. Producer-emitted names,
  tables and links are excluded with the derived outputs.
  The state slot represents the root's one encoded enum. Other fields and
  presence are data. An edge belongs to its source. Unrelated rows, incoming
  links and derived outputs do not enter this class's authored contents.
  The Rust witnesses exercise both images, new descendants, owner attribution,
  outgoing links, replays and a thaw with a hidden edit.
Unmodeled Rust paths: storage encoding, action syntax, scheduling, and local
undo/redo selecting an existing immutable pin. No historical authorization is
assumed. The projection lemma only uses visible owner paths.
Rust witnesses:
  crates/worth-query-open/tests/suite/frozen_class.rs::every_write_kind_matches_the_frozen_class_vector
  crates/worth-query-open/tests/suite/frozen_class/frozen_ownership.rs::released_item_beside_drafts
  crates/worth-query-open/tests/suite/frozen_class/declared_names.rs::persistent_names_cannot_change_while_a_class_is_frozen
  crates/worth-query-open/tests/suite/frozen_class/declared_names.rs::a_name_only_change_is_checked_in_previews_and_at_landing
  crates/worth-home/tests/suite/named_edge_authority.rs::a_frozen_class_guards_edge_names_at_the_source_only
  crates/worth-query-open/tests/suite/frozen_class/frozen_ownership.rs::owned_finishes_and_their_looks_follow_the_item_state
  crates/worth-query-open/tests/suite/frozen_class.rs::hidden_thaw_cannot_edit_or_refreeze_in_one_commit
  crates/worth-relational/tests/suite/co_disclosure_schemas.rs::nested_ownership_is_acyclic_and_single_parent
-/
import ClassOwnerProjection

namespace FrozenClass
open ClassOwnerProjection

inductive WriteKind where
  | action | merge | forward | pick | revert
  deriving DecidableEq, BEq

inductive Slot where
  | field (index : Nat)
  | outgoing (relation target : Nat)
  deriving DecidableEq

structure Image where
  rows : Side
  frozen : Nat → Bool
  content : Nat → Nat → Slot → Option Nat

/-- Arbitrary depth, including a member absent from the other image. -/
inductive Member (s : Side) (root : Nat) : Nat → Prop where
  | here : Member s root root
  | childOf {row parent} : (s row).via = some parent → Member s root parent → Member s root row

/-- A disclosed chain resolves to the same root as the full check. -/
inductive Projected (k : Nat → Kind) (s : Side) (root : Nat) : Nat → Prop where
  | here : Projected k s root root
  | childOf {row parent} : owner k s row = some (.ownedBy parent) →
      Projected k s root parent → Projected k s root row

theorem projected_member {k : Nat → Kind} {s : Side} {root row : Nat}
    (p : Projected k s root row) : Member s root row := by
  induction p with
  | here => exact .here
  | @childOf r parent h _ ih =>
    apply Member.childOf (parent := parent) _ ih
    cases hk : k r <;> cases hv : (s r).via <;> simp [owner, hk, hv] at h
    split at h <;> simp_all

def checked : WriteKind → Bool
  | .merge => true
  | .action | .forward | .pick | .revert => true

def authored : Slot → Bool
  | .field _ => true
  | .outgoing _ _ => true

def permitted (w : WriteKind) (slot : Slot) (old new changed : Bool) : Bool :=
  !(checked w && authored slot && changed) || !(old || new)

/-- All differing cells of both member projections enter the same decision.
The state coordinate itself is separate from authored content. -/
def Step (w : WriteKind) (a b : Image) : Prop :=
  ∀ root table row slot, Member a.rows root row ∨ Member b.rows root row →
    permitted w slot (a.frozen root) (b.frozen root)
      (decide (a.content table row slot ≠ b.content table row slot)) = true

def Constant (a b : Image) (root : Nat) : Prop :=
  ∀ (table row : Nat) (slot : Slot), Member a.rows root row ∨ Member b.rows root row →
    a.content table row slot = b.content table row slot

theorem frozen_class_is_constant (w : WriteKind) (a b : Image) (root : Nat)
    (step : Step w a b) (locked : a.frozen root = true ∨ b.frozen root = true) :
    Constant a b root := by
  intro table row slot member
  have ok := step root table row slot member
  cases w <;> cases slot <;> rcases locked with h | h <;>
    simp [permitted, checked, authored, h] at ok <;> exact ok

theorem leaving_the_state_changes_nothing_else (w : WriteKind) (a b : Image) (root : Nat)
    (step : Step w a b) (old : a.frozen root = true) (_new : b.frozen root = false) :
    Constant a b root :=
  frozen_class_is_constant w a b root step (.inl old)

theorem disclosed_child_constant (w : WriteKind) (a b : Image) (root table row : Nat)
    (slot : Slot) (k : Nat → Kind) (path : Projected k a.rows root row)
    (step : Step w a b) (old : a.frozen root = true) :
    a.content table row slot = b.content table row slot :=
  frozen_class_is_constant w a b root step (.inl old) table row slot (.inl (projected_member path))

def writeKinds : List WriteKind := [.action, .merge, .forward, .pick, .revert]

def outcomes : List Bool := writeKinds.flatMap fun w =>
  [Slot.field 1, .outgoing 2 3].flatMap fun slot =>
    [true, false].map fun old => permitted w slot old (old && w != .forward) true

theorem write_vector : outcomes = [false, true, false, true, false, true, false, true, false, true, false, true, false, true, false, true, false, true, false, true] := by decide

#print axioms frozen_class_is_constant
#print axioms leaving_the_state_changes_nothing_else
end FrozenClass
