/- Assumptions & Code-Path Map
System guarantee: twin_worlds_agree. Candidates may arrive in any order.
crates/worth-relational/src/commit/settle/materialize.rs observes_output supplies opening and candidate
visibility. crates/worth-relational/src/commit/emissions/cohort.rs Cohort::judge chooses the least
disclosed diagnostic, Work::checkpoint never spends for private probes.
A hidden-only breach has the single generic denial, the one a hidden producer
refusal has. The bit that a commit
failed is public. The model assumes equal public actions and tests the
diagnostic, successful wakes and binding cost, excluding callback scheduling.
Mutants skip one head, leak the first encounter, or charge hidden work.
Rust witnesses:
  crates/worth-query-host/tests/suite/bank_world/linked_ledger/competing_claims.rs::disclosure_twins_choose_the_visible_failure_in_either_order
  crates/worth-query-host/tests/suite/bank_world/linked_ledger/competing_claims.rs::disclosure_twins_foreign_keys_are_absent
  crates/worth-query-host/tests/suite/keyed_outputs/ranked_keys.rs::disclosure_twins_hide_the_ranked_keys_contest_in_both_orders
-/
import Std
namespace CohortDisclosure

structure Event where
  opening : Bool
  candidate : Bool
  code : Nat
  failed : Bool

def visible (e : Event) := e.opening && e.candidate

def failures (es : List Event) :=
  (es.filter fun e => e.failed && visible e).map Event.code

def least : List Nat → Option Nat
  | [] => none
  | x :: xs => some (min x ((least xs).getD x))

private theorem canonical {xs ys : List Nat} (p : xs.Perm ys) : least xs = least ys := by
  induction p with
  | nil => rfl
  | cons x _ ih => simp [least, ih]
  | swap x y xs =>
    cases h : least xs <;> simp [least, h] <;> omega
  | trans _ _ a b => exact a.trans b

def report (es : List Event) :=
  (least (failures es), (es.filter visible).length, es.any Event.failed)

theorem twin_worlds_agree (xs ys : List Event)
    (shown : (xs.filter visible).Perm (ys.filter visible))
    (outcome : xs.any Event.failed = ys.any Event.failed) : report xs = report ys := by
  have same : (failures xs).Perm (failures ys) := by
    simpa [failures,List.filter_filter] using (shown.filter Event.failed).map Event.code
  exact Prod.ext (canonical same) (Prod.ext shown.length_eq outcome)

def visibleFailure : Event := ⟨true,true,3,true⟩
def hidden : Event := ⟨false,true,1,true⟩
def revoked : Event := ⟨true,false,2,true⟩
def disclosureVector : List Nat := [3,3,0]
theorem diagnostics :
    [[hidden,visibleFailure],[visibleFailure,revoked],[hidden,revoked]].map
      (fun es => (report es).1.getD 0) = disclosureVector ∧
    report [visibleFailure,hidden] = (some 3,1,true) := by decide
end CohortDisclosure
