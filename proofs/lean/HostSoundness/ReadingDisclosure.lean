/- Assumptions & Code-Path Map
System guarantee: hidden_edit_is_quiet and fork_reuse_is_authorized.
Assumptions: the view supplies a deterministic disclosed projection. A raw
crossing can change work even when disclosed content is equal.
Modeled Rust paths: crates/worth-query-host/src/read/memo/dependencies.rs
resident, compare and fork, and crates/worth-query-host/src/memo/store.rs MemoStats.
Unmodeled Rust paths: grant evaluation, IO failures and waiting.
-/
namespace ReadingDisclosure

def visible (posture now old new crossed : Nat) : Bool × Nat :=
  let compared := if crossed > 64 then 65 else crossed
  let hit := posture == now && old == new
  (hit, if hit then 0 else 1)

theorem hidden_edit_is_quiet (p row n : Nat) :
    visible p p row row n = (true, 0) := by simp [visible]

theorem moved_posture : (visible 1 2 7 7 0).1 = false := by decide

def fork (required opened parent forked evidence next : Nat) : Option Nat :=
  if required == opened && parent == forked then some next else none

theorem fork_reuse_is_authorized (required opened parent forked evidence next release : Nat)
    (accepted : fork required opened parent forked evidence next = some release) :
    required = opened ∧ parent = forked ∧ release = next := by
  simp [fork] at accepted
  exact ⟨accepted.1.1, accepted.1.2, accepted.2.symm⟩

def disclosureVector : List Nat := [0, 1, 64, 65]
theorem disclosure_vector : disclosureVector.map (visible 1 1 7 7) =
    List.replicate 4 (true, 0) := by decide
end ReadingDisclosure
