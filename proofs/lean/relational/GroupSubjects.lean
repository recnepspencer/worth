/- Assumptions & Code-Path Map
System guarantee: occupancy_step_eq_cold, move_touches_two and retire_retracts_all.
Assumptions: in crates/worth-relational/src/commit/emissions/groups.rs collect partitions member ids into
survivors, departures and arrivals once per address. The old-only and swap
vectors exercise both ends. Mutants drop the old end, restart on swap or
keep a withdrawn output. No arithmetic overflow (crates/worth-relational/src/kernel/group_occupancy.rs
group_step rejects it). Input identities and disclosures are supplied by
crates/worth-relational/src/schema/occupancy.rs and the class registry.
Modeled Rust paths: group_move, group_step, close and emissions::retract
in crates/worth-relational/src. Stockroom waves replay the vector on Home.
Unmodeled Rust paths: storage encoding, disclosure checks and name splits.

Rust witnesses:
  crates/worth-query-host/tests/suite/stockroom/waves/conformance.rs::group_subject_vector
-/
namespace GroupSubjects

def step (prior removed added : Nat) := prior - removed + added

theorem occupancy_step_eq_cold (kept gone fresh : List Nat) :
    step (kept ++ gone).length gone.length fresh.length = (kept ++ fresh).length := by
  simp [step]

def touches (old next : Nat) := if old = next then [] else [old, next]

theorem move_touches_two (old next : Nat) (different : old ≠ next) :
    touches old next = [old, next] ∧ (touches old next).length ≤ 2 := by
  simp [touches, different]

def settle (prior removed added : Nat) (rows : List Nat) :=
  if step prior removed added = 0 then [] else rows

theorem retire_retracts_all (n : Nat) (rows : List Nat) :
    settle n n 0 rows = [] := by simp [settle, step]

def epoch (prior removed added life : Nat) :=
  if prior = 0 ∧ step prior removed added > 0 then life + 1 else life

theorem swap_continuous (prior added life : Nat) (h : prior > 0) :
    epoch prior prior added life = life := by simp [epoch, Nat.ne_of_gt h]

-- Prior, departures, arrivals, final count, total incarnations begun
-- starting with one previously minted identity.
def group_subject_vector : List (List Nat) :=
  [[0,0,1,1,2],[1,1,1,1,1],[1,0,1,2,1],[2,1,0,1,1],[1,1,0,0,1]]

def observe (p r a : Nat) := [p,r,a,step p r a,epoch p r a 1]

theorem group_vectors :
    [observe 0 0 1,observe 1 1 1,observe 1 0 1,observe 2 1 0,observe 1 1 0] =
      group_subject_vector := by decide
end GroupSubjects
