/- Assumptions & Code-Path Map
System guarantee: hidden_edit_is_quiet and fork_reuse_is_authorized.
Assumptions: the view supplies a deterministic disclosed projection. A raw
crossing can change work even when disclosed content is equal.
Modeled Rust paths: crates/worth-query-host/src/read/memo/dependencies.rs
resident, compare and fork, and crates/worth-query-host/src/memo/store.rs MemoStats.
Unmodeled Rust paths: grant evaluation, IO failures and waiting.
-/
namespace ReadingDisclosure

def lookup (posture now : Nat) (variants : List Nat) (new crossed : Nat) :=
  let compared := if crossed > 64 then 66 else crossed
  let hit := posture == now && variants.any (fun old => old == new)
  ((hit, if hit then 0 else 1), compared)

theorem hidden_edit_is_quiet (p row n : Nat) (variants : List Nat)
    (known : row ∈ variants) : (lookup p p variants row n).1 = (true, 0) := by
  have hit : variants.any (fun old => old == row) = true :=
    List.any_eq_true.mpr ⟨row, known, by simp⟩
  simp [lookup, hit]

theorem moved_posture : (lookup 1 2 [7] 7 0).1.1 = false := by decide

structure View where
  raw : Nat
  disclose : Nat → Option Nat
  evidence : Nat

def fork (required opened : Nat) (parent forked : View) : Option Nat :=
  if required == opened && parent.disclose parent.raw == forked.disclose forked.raw
  then some forked.evidence else none

theorem fork_reuse_is_authorized (required opened : Nat) (parent forked : View) (release : Nat)
    (accepted : fork required opened parent forked = some release) :
    required = opened ∧ parent.disclose parent.raw = forked.disclose forked.raw ∧
    release = forked.evidence := by
  simp [fork] at accepted
  exact ⟨accepted.1.1, accepted.1.2, accepted.2.symm⟩

def disclosureVector : List Nat := [0, 1, 64, 65]
theorem disclosure_vector : disclosureVector.map (fun n => lookup 1 1 [0,7] 7 n) =
    [((true,0),0), ((true,0),1), ((true,0),64), ((true,0),66)] := by decide


-- Grants in the two views are independent. Raw equality does not imply reuse.
def forkVector : List (Nat × Nat) := [(1,1),(1,0),(0,1),(0,0)]
def replayFork (grants : Nat × Nat) : Nat :=
  let view := fun (granted evidence : Nat) =>
    View.mk 7 (fun n => if granted = 1 then some n else none) evidence
  (fork 1 1 (view grants.1 2) (view grants.2 1)).getD 0

theorem fork_vector : forkVector.map replayFork = [1,0,0,1] := by decide

end ReadingDisclosure
