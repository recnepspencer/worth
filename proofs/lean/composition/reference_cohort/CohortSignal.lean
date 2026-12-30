/- Assumptions & Code-Path Map
System guarantee: warm_equals_cold and restore_sound. Identical writer
inputs supply proposed rows. The opening incident edges are exactly Role.
crates/worth-relational/src/commit/emissions/cohort.rs::Cohort::judge_departures
uses the incremental check, while crates/worth-relational/src/commit/stage.rs::stage_commit
replays immutable writes. The independent oracle enumerates surviving roles.
Mutants skip clean roles or admit a mismatching image. Physical pages, IO
failure, and callback determinism are environment assumptions.
Rust witnesses:
  crates/worth-query-host/tests/suite/stock_ledger.rs::cannot_withdraw_a_posted_lot
-/
import ReferenceCohort
open ReferenceCohort
namespace CohortSignal

structure Outcome where
  image : Image
  refusals : List Role
  deriving DecidableEq

def settle (base next : Image) (checks : List Role) : Outcome :=
  -- Project the failure set into the same canonical order on both paths.
  let failures := next.roles.filter fun r => decide (r ∈ checks)
  if failures.isEmpty then ⟨next, []⟩ else ⟨base, failures⟩

def warm (base next : Image) := settle base next (judged next.changes next.roles)
def cold (base next : Image) := settle base next (oracle next.changes next.roles)
theorem warm_equals_cold (base next : Image) : warm base next = cold base next := by
  simp [warm, cold, settle, withdrawal_exact]

def restore (base next raw : Image) : Option Image :=
  if (warm base next).image = raw ∧ (warm base next).refusals = [] then some raw else none

theorem restore_sound (base next raw out : Image) (ok : restore base next raw = some out) :
    out = (cold base next).image ∧ (cold base next).refusals = [] := by
  unfold restore at ok
  split at ok
  · rename_i admitted
    rw [← warm_equals_cold, ← Option.some.inj ok]
    exact ⟨admitted.1.symm, admitted.2⟩
  · contradiction

def historyVector : List Nat := [0,1,0,1,0]
theorem history :
    [pair, {pair with changes := removed}, pair, {pair with changes := removed}, pair].map
     (fun h => (warm pair h).refusals.length) = historyVector ∧
    restore initial pair pair = some pair ∧ restore initial pair initial = none := by decide
end CohortSignal
