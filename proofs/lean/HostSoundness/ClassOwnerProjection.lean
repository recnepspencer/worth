/-!
# A change's class owner is a function of what its side discloses

A row change names the row's class owner on each side: the earlier pin and
the later one, or a merge's target before and as merged. Each side resolves
it under its own disclosure: a row the audience does not see there has no
owner, whether it is absent or hidden, so a row that only came into sight
answers exactly as one newly born (S8). A root names itself, a child names
its owner through its class's `via`, and a row outside every class is
unclassed.

`owner_noninterference` is the claim: two sides that disclose the same rows,
with the same `via` on each, give every row the same owner, however their
hidden rows differ. `hidden_has_no_owner` is its corollary for one row.
`codisclosed_child_names_its_owner` holds on a side that discloses a child
exactly with its owner, as one commit's own rights do. A historical pin is
not such a side: it is fenced row by row by the head's rights, so a child
deleted since can stay visible there while its owner has since inherited a
denial. `withheld_owner_is_undisclosed` says what that child answers: its
owner is `undisclosed`, never the withheld row.
-/

/- Assumptions & Code-Path Map
System guarantee: `owner_noninterference`, `hidden_has_no_owner`,
`codisclosed_child_names_its_owner`, `withheld_owner_is_undisclosed`,
`owner_vector` and `withheld_owner_vector`.

Assumptions:
  A1 Disclosure of a row is one decision per side: the view's (or a merge's
     proposed rows') `Disclosure`, read once for the row's placement
     (`Disclosed::admits`, crates/worth-relational/src/view/walks.rs).
  A2 A co-disclosed child sits in its owner's scope, holds no grant of its
     own, inherits its owner's rights through its `via`, and always names
     one owner (`CoDisclosure::validate`, crates/worth-schema/src/disclosure.rs;
     a `via` field is a required `EntityRef`, crates/worth-macros/src/class.rs).
     `CoDisclosed` states it for one commit's rights. A historical side is
     judged under its commit's rights and the head's together
     (`ReadView::disclose_commit`, crates/worth-relational/src/view/mod.rs),
     each row on its own, so it need not be `CoDisclosed`.

Modeled Rust paths:
  - crates/worth-relational/src/view/class_owner.rs (`disclosed_owner`,
    `ReadView::class_owners`)
  - crates/worth-relational/src/view/landing.rs (`landed_owners`)
  - crates/worth-query-host/src/session/changes.rs (`RowChanges::attributed`)

Unmodeled Rust paths:
  - Which rows a change lists, and its kind: `ReadView::diff_from_within`
    and `landing_onto` decide them from the same two disclosures.
  - Adjacency truncation: a `via` is at most one edge out of a child.

Conformance:
  - `ownerCases` and `owner_vector` are replayed by
    crates/worth-query-host/tests/suite/bank_world/owner_vectors.rs: each case
    is realized on a bank home (a north reader; hidden rows in the south),
    and production's `RowChange` owners must match.
  - `withheld_owner_vector` is replayed by
    crates/worth-query-host/tests/suite/inherited_catalog/withheld_owner.rs:
    a lot is deleted while its entry comes to inherit a denial, and the
    lot's `RowChange` owners must match.

Rust witnesses:
  crates/worth-query-host/tests/suite/bank_world/owner_vectors.rs::production_owners_match_the_lean_owner_vector
  crates/worth-query-host/tests/suite/inherited_catalog/withheld_owner.rs::a_deleted_lot_whose_entry_inherited_a_denial_names_no_owner
-/

namespace ClassOwnerProjection

/-- The class a row's table belongs to. -/
inductive Kind
  | root
  | child
  | unclassed
deriving DecidableEq, Repr

/-- A visible row's class owner. -/
inductive Owner
  | root (row : Nat)
  | ownedBy (owner : Nat)
  | unclassed
  | undisclosed
deriving DecidableEq, Repr

/-- One row as a side holds it: whether it is there, whether the audience
may read it there, and the owner its `via` names. -/
structure Row where
  present : Bool
  readable : Bool
  via : Option Nat
deriving DecidableEq, Repr

/-- One side of a change: every row, by id. -/
abbrev Side := Nat → Row

/-- Whether the audience sees `e` on side `s`. -/
def shown (s : Side) (e : Nat) : Bool := (s e).present && (s e).readable

/-- `e`'s class owner on side `s`, or `none` when the audience does not see
it there. -/
def owner (kind : Nat → Kind) (s : Side) (e : Nat) : Option Owner :=
  if shown s e then
    some (match kind e with
      | .unclassed => .unclassed
      | .root => .root e
      | .child =>
        match (s e).via with
        | some o => if shown s o then .ownedBy o else .undisclosed
        | none => .undisclosed)
  else none

theorem hidden_has_no_owner (kind : Nat → Kind) (s : Side) (e : Nat)
    (h : shown s e = false) : owner kind s e = none := by
  simp [owner, h]

/-- **Owner non-interference.** Two sides disclosing the same rows, each
visible row naming the same `via`, give every row the same owner. -/
theorem owner_noninterference (kind : Nat → Kind) (s t : Side)
    (same : ∀ x, shown s x = shown t x)
    (via : ∀ x, shown s x = true → (s x).via = (t x).via) (e : Nat) :
    owner kind s e = owner kind t e := by
  unfold owner
  rw [same e]
  by_cases h : shown t e = true
  · have hs : shown s e = true := (same e).trans h
    simp only [h, ite_true]
    rw [via e hs]
    cases (t e).via with
    | none => rfl
    | some o => simp [same o]
  · simp [h]

/-- A side on which every visible child names a visible owner. -/
def CoDisclosed (kind : Nat → Kind) (s : Side) : Prop :=
  ∀ x, kind x = .child → shown s x = true → ∃ o, (s x).via = some o ∧ shown s o = true

theorem codisclosed_child_names_its_owner (kind : Nat → Kind) (s : Side)
    (law : CoDisclosed kind s) (e : Nat) : owner kind s e ≠ some .undisclosed := by
  unfold owner
  by_cases h : shown s e = true
  · simp only [h, ite_true, ne_eq, Option.some.injEq]
    cases hk : kind e with
    | unclassed => simp
    | root => simp
    | child =>
      obtain ⟨o, hv, ho⟩ := law e hk h
      simp [hv, ho]
  · simp [h]

/-- **A withheld owner.** A visible child whose `via` names a row its side
does not show answers `undisclosed`, and so never names that row. -/
theorem withheld_owner_is_undisclosed (kind : Nat → Kind) (s : Side) (e o : Nat)
    (child : kind e = .child) (seen : shown s e = true) (via : (s e).via = some o)
    (withheld : shown s o = false) : owner kind s e = some .undisclosed := by
  simp [owner, child, seen, via, withheld]

/-! ## The cases production replays

Row 0 is the row under test; for a child, row 1 is its owner, present and
readable with it, as A2 has it. A row is readable where it sits in the
reader's partition. Each case is `(kind, present before, readable before,
present after, readable after)`. -/

/-- One side of a case: row 0 and, for a child, its owner 1. -/
def sideOf (k : Kind) (present readable : Bool) : Side := fun e =>
  if e = 0 then ⟨present, readable, if k = .child then some 1 else none⟩
  else if e = 1 ∧ k = .child then ⟨present, readable, none⟩
  else ⟨false, false, none⟩

def kindOf (k : Kind) : Nat → Kind := fun e => if e = 0 then k else .root

def ownerCases : List (Kind × Bool × Bool × Bool × Bool) :=
  [(.root, false, false, true, true), (.child, false, false, true, true),
   (.unclassed, false, false, true, true), (.root, true, false, true, true),
   (.child, true, false, true, true), (.unclassed, true, false, true, true),
   (.root, true, true, true, true), (.child, true, true, true, true),
   (.unclassed, true, true, true, true), (.root, true, true, false, false),
   (.child, true, true, false, false), (.child, true, true, true, false)]

def decideOwners (c : Kind × Bool × Bool × Bool × Bool) : Option Owner × Option Owner :=
  let (k, pb, rb, pa, ra) := c
  (owner (kindOf k) (sideOf k pb rb) 0, owner (kindOf k) (sideOf k pa ra) 0)

theorem owner_vector :
    ownerCases.map decideOwners =
      [(none, some (.root 0)), (none, some (.ownedBy 1)), (none, some .unclassed),
       (none, some (.root 0)), (none, some (.ownedBy 1)), (none, some .unclassed),
       (some (.root 0), some (.root 0)), (some (.ownedBy 1), some (.ownedBy 1)),
       (some .unclassed, some .unclassed), (some (.root 0), none),
       (some (.ownedBy 1), none), (some (.ownedBy 1), none)] := by
  decide

/-- The side of the withheld-owner case: child 0, present as `child` says
and readable where it sits, names owner 1, which is present and withheld. -/
def withheldSide (child : Bool) : Side := fun e =>
  if e = 0 then ⟨child, true, some 1⟩
  else if e = 1 then ⟨true, false, none⟩
  else ⟨false, false, none⟩

/-- Before, the child is seen beside its withheld owner; after, it is
deleted. Neither side names row 1. -/
theorem withheld_owner_vector :
    (owner (kindOf .child) (withheldSide true) 0, owner (kindOf .child) (withheldSide false) 0) =
      (some .undisclosed, none) := by
  decide

end ClassOwnerProjection
