/-
Assumptions & Code-Path Map
* Each occurrence represents one paired, present standing in a settled
  destination. Row identity, schema admission, storage and disclosure are
  outside this model. The gate sees the full destination, including unchanged
  rows. Filtering preserves the order supplied by the index.
* compiled follows crates/worth-query-decl/src/program/policy.rs.
* posted follows crates/worth-query-settle/src/schema/naming.rs::lower_standings.
* judged follows crates/worth-relational/src/indexes/tracked.rs::IndexSet::broken
  and crates/worth-relational/src/constraints/gates.rs.
* standingGateVector is exercised by crates/worth-query-host/tests/suite/publication_gates/references.rs.

Rust witnesses:
  crates/worth-query-host/tests/suite/publication_gates/references.rs::two_assemblies_repair_a_read_only_part_independently_and_study_debt_stays_local
-/
namespace StandingGate
inductive Policy where
  | ask | block (gate : Nat) | clear

inductive State where
  | live | choose | retired | unresolved
  deriving DecidableEq

structure Pick where
  policy : Policy
  state : State
  changed : Bool

def compiled (g : Nat) : Policy → Bool
  | .block k => g == k
  | _ => true

def posted (p : Pick) : Bool := p.state != .live

def fails (g : Nat) (p : Pick) : Bool :=
  compiled g p.policy && match p.policy with
    | .clear => p.state == .unresolved
    | _ => true

def judged (g : Nat) (rows : List Pick) : List Pick :=
  (rows.filter posted).filter (fails g)

def obligation (g : Nat) (p : Pick) : Prop :=
  match p.state, p.policy with
    | .live, _ => False
    | .unresolved, .clear => True
    | _, .clear => False
    | _, .ask => True
    | _, .block k => g = k

theorem every_broken_pick_is_judged (g : Nat) (rows : List Pick) (p : Pick) :
    p ∈ judged g rows ↔ p ∈ rows ∧ obligation g p := by
  rcases p with ⟨policy, state, changed⟩
  cases policy <;> cases state <;>
    simp [judged, posted, fails, compiled, obligation]

theorem active_gate_complete (g : Nat) (rows : List Pick) :
    judged g rows = [] ↔ ∀ p ∈ rows, ¬ obligation g p := by
  constructor
  · intro h p hp ho
    have member := (every_broken_pick_is_judged g rows p).mpr ⟨hp, ho⟩
    simp [h] at member
  · intro h
    apply List.eq_nil_iff_forall_not_mem.mpr
    intro p member
    obtain ⟨hp, ho⟩ := (every_broken_pick_is_judged g rows p).mp member
    exact h p hp ho

def split : List Pick :=
  [⟨.ask, .choose, false⟩, ⟨.ask, .choose, false⟩, ⟨.block 2, .choose, false⟩]

def standingGateVector : List Nat := [2, 3, 1, 0]

theorem vector_conforms :
    [(judged 1 split).length, (judged 2 split).length,
     (judged 1 (split.drop 1)).length, (judged 1 (split.drop 2)).length] =
      standingGateVector := by decide
end StandingGate
