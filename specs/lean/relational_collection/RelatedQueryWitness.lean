import Std

namespace RelationalCollection

/-- The target probes of one adjacency-list visit, through the first match.
The executor records the list revision independently of this prefix. On a
memo hit, the first evaluation has already contributed the target's facts. -/
def consulted (predicate : α → Bool) : List α → List α
  | [] => []
  | a :: rest => if predicate a then [a] else a :: consulted predicate rest

/-- An equal adjacency revision supplies the same live neighbor list. If
every probed target verdict is preserved by its observed facts, the semi-join
verdict is equal even when an unprobed target changes. This covers an empty
list and the complete negative probe when no target matched. -/
theorem exists_eq_of_consulted_eq (before after : α → Bool) (neighbors : List α)
    (same : ∀ target ∈ consulted before neighbors, before target = after target) :
    neighbors.any before = neighbors.any after := by
  induction neighbors with
  | nil => rfl
  | cons a rest ih =>
    have head : before a = after a := same a (by
      simp only [consulted]
      split <;> simp)
    cases verdict : before a with
    | false =>
      have tail : ∀ target ∈ consulted before rest, before target = after target := by
        intro target member
        apply same target
        simp [consulted, verdict, member]
      simp only [List.any_cons, verdict, ← head, Bool.false_or]
      exact ih tail
    | true =>
      simp only [List.any_cons, verdict, ← head, Bool.true_or]

/-- The anti-join complements the same verdict, including for an excluded
root whose positive match justified its exclusion. -/
theorem not_exists_eq_of_consulted_eq (before after : α → Bool) (neighbors : List α)
    (same : ∀ target ∈ consulted before neighbors, before target = after target) :
    Bool.not (neighbors.any before) = Bool.not (neighbors.any after) := by
  rw [exists_eq_of_consulted_eq before after neighbors same]

end RelationalCollection
