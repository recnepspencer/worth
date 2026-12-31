/- Assumptions & Code-Path Map
System guarantee: lineage_moves_names_not_ids. Claims and publication come
from ReferenceCohort. A name may carry a restored holder only when no live
key stands. crates/worth-relational/src/commit/emissions/write.rs Context::claim and Pool::bind_renewals
choose the opening holder before a restoration or fresh mint. Injection of
fresh minting and validation of the restoration are environment assumptions.
The remint mutant makes a keeper replace a live holder. No import or WAL.
A keeper-only rename carries its holder ID to the new key when that key
is vacant. The old address can be refilled by a sibling. The inline Verus
sibling_handoff guard protects the reserved ID during that transfer.
Rust witnesses:
  crates/worth-query-host/tests/suite/bank_world/linked_ledger/renames.rs::two_keepers_can_refill_each_others_vacated_keys
  crates/worth-query-host/tests/suite/keyed_outputs/links_and_lineage/departing/carried_names.rs::a_renewable_root_preserves_only_the_unconsumed_holder
  crates/worth-query-host/tests/suite/bank_world/linked_ledger.rs::linked_ledger_survives_a_subject_transfer_and_refuses_cold_competition
  crates/worth-query-host/tests/suite/keyed_outputs/cyclic_references.rs::rim_closes_before_inspection
-/
import ReferenceCohort
open ReferenceCohort
namespace CohortNames

inductive Plan where
  | birth
  | split (parent : Nat)
  | renewal (restored : Nat)
  | keeper (holder : Nat)

def offer (p : Plan) (mint : Nat) : Nat :=
  match p with
  | .birth | .split _ => mint
  | .renewal id | .keeper id => id

def carry (old : Claims) (key : Address) (mint : Nat) (p : Plan) :=
  reserve old key (offer p mint)

theorem lineage_moves_names_not_ids (old : Claims) (key : Address) (mint id : Nat)
    (p : Plan) (live : old key = some id) :
    carry old key mint p = id ∧
    publish [(key, carry old key mint p)] [key] = some [id] ∧
    lookup [(key, carry old key mint p)] key = [id] := by
  have kept : carry old key mint p = id := by
    exact live_key_keeps_id old key id (offer p mint) live
  simp [kept, publish, resolve, lookup]

def lineageVector : List Nat := [0,0,0,1]
theorem lineage :
    [carry (fun _ => none) a 0 .birth, carry (fun _ => some 0) a 1 (.renewal 1),
     carry (fun _ => none) a 1 (.renewal 0), carry (fun _ => none) a 1 .birth] = lineageVector := by decide
end CohortNames
