/-!
# Distinct signers across approval clauses

`QuorumExpr::AllDistinct` asks that every clause's threshold be filled by
different approvers: one principal holding two clauses' qualifications fills
one slot, never two. That is a bipartite matching of the clauses' slots to
the approvers. Production decides it by augmenting paths, moving an earlier
slot to another eligible approver when a later one needs its holder.

`fits` is the plain search: try every approver for the first slot and
recurse on the rest without it. `fits_iff` proves it answers exactly whether
an assignment of pairwise different approvers to the slots exists. The
conformance vectors are its answers over every eligibility pattern of three
approvers, which production must reproduce: a greedy first-fit allocator
already fails on two of these cells, and counting each clause alone (every
threshold met) accepts cells no assignment fills.

Mutant check (`mutants.py`): keeping an approver available after it fills a
slot breaks `fits_iff` and `a_dual_holder_fills_one_slot`; committing each
slot to its first eligible approver breaks
`a_later_clause_moves_an_earlier_slot` and `allocation_vector`; counting a
clause as one slot whatever its count breaks both as well.
-/

/- Assumptions & Code-Path Map
System guarantee: an `AllDistinct` quorum is met exactly when some
assignment of pairwise different counted approvers fills every slot of
every clause (`fits_iff`), so a dual-holder fills one slot
(`a_dual_holder_fills_one_slot`) and a slot moves off an approver a later
clause needs (`a_later_clause_moves_an_earlier_slot`).

Assumptions:
  A1 Which approvers a clause may count (active, reading every touched row,
     not the lander, holding the ability and the group on the target, apart
     from authors and their linked identities) is decided per approver
     before allocation: `Voter::assess` and `counting`
     (crates/worth-authz/src/governance/quorum.rs). Here a slot is the list
     of approvers eligible for it.
  A2 A clause of count `n` contributes `n` slots sharing one eligible list:
     `thresholds` (crates/worth-authz/src/governance/quorum.rs) and
     `Allocation::require` (crates/worth-authz/src/governance/allocation.rs).
  A3 Approvers are pairwise different; production refuses a repeated one
     (`tally`, crates/worth-authz/src/governance/quorum.rs).

Modeled Rust paths: crates/worth-authz/src/governance/allocation.rs
  (`Allocation::possible`, `augment`), crates/worth-authz/src/governance/quorum.rs
  (`thresholds`).

Unmodeled Rust paths: three-valued unknown authors (a clause turning on
  them is undecided whatever the allocation: Governance.lean in
  proofs/lean/HostSoundness), linked-identity closure (the traversal of
  crates/worth-authz/src/rebac/traversal.rs), and the branch's stored group
  thresholds (crates/worth-relational/src/constraints/branch_plane.rs).

Conformance: crates/worth-authz/tests/suite/approval_quorums/allocation.rs
builds every cell of `allocationCells` as group memberships in a fact world,
decides it through `BranchAuthorization::quorum_progress`, and compares with
`allocationVector`.

Rust witnesses:
  crates/worth-authz/tests/suite/approval_quorums/allocation.rs::distinct_signers_are_allocated_as_the_lean_search_proves
-/

namespace QuorumAllocation

/-- Whether each slot, in order, can take a different approver of `free`. -/
def fits : List (List Nat) → List Nat → Bool
  | [], _ => true
  | slot :: slots, free => free.any fun p => slot.contains p && fits slots (free.erase p)

/-- `who` fills the slots in order, each with an approver eligible for it. -/
inductive Fills : List (List Nat) → List Nat → Prop
  | nil : Fills [] []
  | cons {slot : List Nat} {slots : List (List Nat)} {p : Nat} {who : List Nat} :
      p ∈ slot → Fills slots who → Fills (slot :: slots) (p :: who)

/-- Pairwise different approvers of `free`, one eligible for each slot. -/
def Allocated (slots : List (List Nat)) (free : List Nat) : Prop :=
  ∃ who : List Nat, Fills slots who ∧ who.Nodup ∧ ∀ p ∈ who, p ∈ free

theorem fits_iff : ∀ (slots : List (List Nat)) (free : List Nat), free.Nodup →
    (fits slots free = true ↔ Allocated slots free)
  | [], free, _ => by
    simp only [fits, true_iff]
    exact ⟨[], .nil, .nil, by simp⟩
  | slot :: slots, free, distinct => by
    constructor
    · intro found
      simp only [fits, List.any_eq_true, Bool.and_eq_true, List.contains_iff_mem] at found
      obtain ⟨p, available, eligible, rest⟩ := found
      obtain ⟨who, filled, apart, within⟩ :=
        (fits_iff slots (free.erase p) (distinct.erase p)).mp rest
      refine ⟨p :: who, .cons eligible filled, List.nodup_cons.mpr ⟨?_, apart⟩, ?_⟩
      · intro again
        exact distinct.not_mem_erase (within p again)
      · intro q hq
        rcases List.mem_cons.mp hq with same | other
        · exact same ▸ available
        · exact List.mem_of_mem_erase (within q other)
    · rintro ⟨who, filled, apart, within⟩
      cases filled with
      | @cons _ _ p rest eligible filled =>
        have ⟨fresh, apart⟩ := List.nodup_cons.mp apart
        simp only [fits, List.any_eq_true, Bool.and_eq_true, List.contains_iff_mem]
        refine ⟨p, within p (by simp), eligible, ?_⟩
        refine (fits_iff slots (free.erase p) (distinct.erase p)).mpr ⟨rest, filled, apart, ?_⟩
        intro q hq
        exact (List.mem_erase_of_ne (by rintro rfl; exact fresh hq)).mpr
          (within q (by simp [hq]))

/-- A clause of `count` slots, each eligible to the same approvers. -/
def slotsOf (clauses : List (Nat × List Nat)) : List (List Nat) :=
  clauses.flatMap fun (count, eligible) => List.replicate count eligible

/-- Whether `clauses` are met by pairwise different approvers of `free`. -/
def met (clauses : List (Nat × List Nat)) (free : List Nat) : Bool :=
  fits (slotsOf clauses) free

theorem a_dual_holder_fills_one_slot :
    met [(1, [0]), (1, [0])] [0] = false ∧ met [(1, [0]), (1, [0, 1])] [0, 1] = true := by
  decide

theorem a_later_clause_moves_an_earlier_slot :
    met [(1, [0, 1]), (1, [0])] [0, 1] = true ∧
      met [(2, [0, 1]), (1, [0])] [0, 1, 2] = false ∧
      met [(2, [0, 1, 2]), (1, [0]), (1, [1, 3])] [0, 1, 2, 3] = true := by
  decide

/-! ## Conformance cells

Three approvers `0`, `1` and `2`. A cell's bits say who may fill which
clause: bit `3 * c + v` lets approver `v` fill clause `c`. -/

def approvers : List Nat := [0, 1, 2]

def eligible (cell clause : Nat) : List Nat :=
  approvers.filter fun v => cell / 2 ^ (3 * clause + v) % 2 == 1

/-- Three clauses of one slot each, over every eligibility pattern. -/
def singleCells : List Nat :=
  (List.range 512).map fun cell =>
    if met [(1, eligible cell 0), (1, eligible cell 1), (1, eligible cell 2)] approvers
    then 1 else 0

/-- A clause of two slots and a clause of one, over every pattern. -/
def pairCells : List Nat :=
  (List.range 64).map fun cell =>
    if met [(2, eligible cell 0), (1, eligible cell 1)] approvers then 1 else 0

def allocationCells : List Nat := singleCells ++ pairCells

def allocationVector : List Nat :=
  [ 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 0, 0, 0, 0, 1, 1, 1, 1,
    0, 0, 1, 1, 0, 0, 1, 1, 0, 0, 1, 1, 0, 0, 1, 1, 0, 0, 1, 1, 1, 1, 1, 1, 0, 0, 1, 1, 1, 1, 1, 1,
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1,
    0, 1, 0, 1, 0, 1, 0, 1, 0, 1, 0, 1, 1, 1, 1, 1, 0, 1, 0, 1, 0, 1, 0, 1, 0, 1, 0, 1, 1, 1, 1, 1,
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 0, 0, 0, 0, 1, 1, 1, 1, 0, 0, 0, 0, 1, 1, 1, 1,
    0, 1, 1, 1, 0, 1, 1, 1, 0, 1, 1, 1, 1, 1, 1, 1, 0, 1, 1, 1, 1, 1, 1, 1, 0, 1, 1, 1, 1, 1, 1, 1,
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 0, 0, 1, 1, 0, 1, 0, 1, 0, 1, 0, 1, 0, 1, 1, 1, 0, 1, 1, 1,
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 0, 0, 1, 1, 0, 1, 0, 1, 0, 1, 0, 1, 0, 1, 1, 1, 0, 1, 1, 1,
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 0, 0, 1, 1, 0, 1, 0, 1, 1, 1, 1, 1, 0, 1, 1, 1, 1, 1, 1, 1,
    0, 0, 1, 1, 0, 0, 1, 1, 0, 0, 1, 1, 0, 0, 1, 1, 0, 1, 1, 1, 1, 1, 1, 1, 0, 1, 1, 1, 1, 1, 1, 1,
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 1, 1, 0, 1, 0, 1, 0, 1, 0, 1, 0, 1, 1, 1, 1, 1, 1, 1,
    0, 1, 0, 1, 0, 1, 0, 1, 0, 1, 1, 1, 1, 1, 1, 1, 0, 1, 0, 1, 0, 1, 0, 1, 0, 1, 1, 1, 1, 1, 1, 1,
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 1, 1, 0, 1, 0, 1, 1, 1, 1, 1, 0, 1, 1, 1, 1, 1, 1, 1,
    0, 1, 1, 1, 0, 1, 1, 1, 0, 1, 1, 1, 1, 1, 1, 1, 0, 1, 1, 1, 1, 1, 1, 1, 0, 1, 1, 1, 1, 1, 1, 1,
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 0, 0, 0, 0, 0, 1, 0, 1, 0, 0, 0, 0, 0, 1, 1, 1,
    0, 0, 0, 1, 0, 0, 0, 1, 0, 0, 0, 1, 0, 0, 1, 1, 0, 0, 0, 1, 0, 1, 0, 1, 0, 0, 0, 1, 0, 1, 1, 1 ]

set_option maxRecDepth 20000 in
theorem allocation_vector : allocationCells = allocationVector := by decide

end QuorumAllocation
