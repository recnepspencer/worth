/- Assumptions & Code-Path Map
System guarantee: onlyAdmitted, exclusive, preciseDrop and durableDispatch.
Modeled Rust paths: crates/worth-query-open/src/builder.rs HomeBuilder::open
and crates/worth-query-open/src/builder/recovery.rs restore_through pass checked input
into crates/worth-query-runtime/src/core/mod.rs Core::open.
Only a checked child consumes a VerifiedPrefix from crates/worth-query-runtime/src/core/backup.rs
Coverage::select. Rust privacy (the opaque_prefix and unfenced_snapshot compile-fail cases)
is an assumption. The model distinguishes missing, mismatched and matching evidence.
crates/worth-query-runtime/src/core/schedules.rs ScheduleRegistration::register and
ScheduleRegistration::drop linearize under one mutex. Live identities are distinct Arc allocations.
The ops turn in crates/worth-query-ops/src/worker.rs HomeWorker::turn receives
only host work. crates/worth-home/src/publish/driving.rs Home::drive_effects
persists a claim before Router::dispatch in crates/worth-query-ops/src/routes.rs.
Assume the store durably commits a successful claim. Mutants remove binding,
prefix, collision, release identity, claim and generation checks.
Unmodeled Rust paths: lowering internals, archive codecs, retries and crashes.
Rust witnesses: crates/worth-query-open/tests/suite/effects_and_schedules/worker/registration.rs::worker_observations_match_the_boundary_vector
and crates/worth-query-open/tests/suite/bank_world/isolated/transient.rs::restore_through_reads_a_transient_blob_after_its_last_history_branch_is_deleted.
-/
namespace OpenAndOpsBoundary

inductive Source where
  | primary
  | child (verified matchesRelease : Bool)

def accepts (checked bindings : Bool) (source : Source) : Bool :=
  checked && bindings && match source with
    | .primary => true
    | .child verified same => verified && same

theorem onlyAdmitted (c b : Bool) (s : Source) :
    accepts c b s = true → c = true ∧ b = true ∧
      (s = .primary ∨ s = .child true true) := by
  cases s with
  | primary => simp [accepts]
  | child v m => cases v <;> cases m <;> simp [accepts]

abbrev Slot := Option Nat

def take (s : Slot) (fixed : Bool) (who : Nat) : Slot × Bool :=
  if s.isNone && !fixed then (some who, true) else (s, false)

def release (s : Slot) (who : Nat) : Slot :=
  if s == some who then none else s

theorem exclusive (s : Slot) (fixed : Bool) (a b : Nat) :
    (take s fixed a).2 = true →
      s = none ∧ fixed = false ∧ take (take s fixed a).1 false b = (some a, false) := by
  cases s <;> cases fixed <;> simp [take]

theorem preciseDrop (a b : Nat) :
    release (some a) b = (if a = b then none else some a) := by
  simp [release]

inductive Ledger where
  | pending
  | claimed (generation : Nat)
  | completed
  deriving DecidableEq

def claim (s : Ledger) (durable : Bool) (g : Nat) : Ledger :=
  if s = .pending ∧ durable then .claimed g else s

def dispatch (s : Ledger) (g : Nat) : Bool :=
  match s with
  | .claimed current => current == g
  | _ => false

theorem durableDispatch (durable : Bool) (g reply : Nat) :
    dispatch (claim .pending durable g) reply = true ↔ durable = true ∧ g = reply := by
  cases durable <;> simp [claim, dispatch]

-- Missing bindings, admitted primary, first and duplicate claims, reclaim,
-- pending, observed durable claim at provider, no second send after completion.
def observations : List Nat := [0, 1, 1, 0, 1, 0, 1, 0]

theorem boundaryVector :
    let first := take none false 1
    let second := take first.1 false 2
    [accepts true false .primary, accepts true true .primary, first.2, second.2,
     (take (release second.1 1) false 2).2, dispatch .pending 1,
     dispatch (claim .pending true 1) 1, dispatch .completed 1].map Bool.toNat = observations := by
  decide

-- Lost archive material, mismatched deployment, checked matching prefix.
def prefixObservations : List Nat := [0, 0, 1]

theorem prefixVector :
    [accepts true true (.child false true), accepts true true (.child true false),
     accepts true true (.child true true)].map Bool.toNat = prefixObservations := by
  decide

end OpenAndOpsBoundary
