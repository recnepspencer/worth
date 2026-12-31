/- Assumptions & Code-Path Map
System guarantee: no_escape and preserves_admission. A captured read during
a callback poisons its answer even when handled. Lowering returns only the
governed policy of a checked program with exactly its declared bindings.
Modeled Rust paths and assumptions:
* crates/worth-query-settle/src/produce/mod.rs::SettlementBindings::finish_governed
  obtains authorization from the program. The policy transformation
  in crates/worth-query-decl/src/program/assembled.rs::ProgramDecl::governed
  is opaque here. The theorem quantifies over the transformation and base policy.
  crates/worth-query-settle/src/rules.rs::RuleRegistry::admit rejects duplicates
  and strays. RuleRegistry::decide checks the declared binding during lowering.
* crates/worth-query-host/src/home/opening.rs::HomeConfig::lower supplies host
  admission. Failed checks, including a missing binding, produce no schema.
* crates/worth-query-settle/src/schema/access.rs::Lowered::confinement borrows the
  registry used by crates/worth-query-settle/src/schema/settlement.rs
  (SettlementConfinement::confine, SettlementConfinement::track_work).
  crates/worth-query-host/src/home/pinned.rs::Pinned::check_read uses it.
  We assume crates/worth-exec/src/helping.rs (HelperThreads::mark_scope,
  HelperThreads::scoped) records a hit on the matching active scope.
* Rust witnesses:
  crates/worth-query-host/tests/suite/footprint_memo/outer_reads.rs::handled_snapshot_reads_match_the_settlement_boundary
  crates/worth-query-host/tests/suite/bound_rules/admission.rs::governed_release_requires_exact_bindings
Unmodeled Rust paths: policy evaluation inside the spine, thread scheduling,
durability, and callback computations other than caught outer reads.
-/
namespace SettleBoundary

structure Installed where
  policy : Nat
  scope : Nat

def finish (checked exact : Bool) (govern : Nat → Nat) (base scope : Nat) : Option Installed :=
  if checked && exact then some ⟨govern base, scope⟩ else none

theorem preserves_admission (checked exact : Bool) (g : Nat → Nat) (p s : Nat) (i : Installed)
    (h : finish checked exact g p s = some i) :
    checked = true ∧ exact = true ∧ i.policy = g p ∧ i.scope = s := by
  cases checked <;> cases exact <;> simp [finish] at h
  subst i
  simp

-- Settlement registers a callback under s. The helper inherits that scope
-- through Work. The host checks its borrowed scope. An unrelated or finished
-- callback has no registration. Return both the read and final answer verdict.
def observe (i : Installed) (s : Nat) (helper active handled : Bool) : Bool × Bool :=
  let caller := if active then some s else none
  let worker := caller
  let registered := if helper then worker else caller
  let refused := registered == some i.scope
  let answered := !refused || handled
  (!refused, answered && !refused)

theorem no_escape (c e : Bool) (g : Nat → Nat) (p s : Nat) (i : Installed)
    (h : finish c e g p s = some i) (helper handled : Bool) :
    observe i s helper true handled = (false, false) := by
  have same := (preserves_admission c e g p s i h).2.2.2
  cases helper <;> simp [observe, same]

def readVector : List Bool := [true, false, false, true]
theorem captured_reads :
    [ (observe ⟨7, 3⟩ 3 false false false).1, (observe ⟨7, 3⟩ 3 false true true).2,
      (observe ⟨7, 3⟩ 3 true true true).2, (observe ⟨7, 3⟩ 3 true false false).1 ] = readVector := by decide

def releaseVector : List Bool := [false, true, false]
theorem checked_releases :
    [ (finish true false Nat.succ 6 3).isSome, (finish true true Nat.succ 6 3).isSome,
      (finish false true Nat.succ 6 3).isSome ] = releaseVector := by decide

end SettleBoundary
