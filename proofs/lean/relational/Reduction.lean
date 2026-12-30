/- Assumptions & Code-Path Map
The ordered monoid of crates/worth-value/src/summary.rs is a premise, not
a consequence of finite sample checks. Tree brackets the ordered runs of
crates/worth-ptree/src/summary.rs and crates/worth-ptree/src/node.rs.
Within one group, ranks represent the field and immutable member ID.
A put or deletion in crates/worth-ptree/src/edit.rs replaces the equal key
between the two strict ranges. We model those ranges extensionally, not
separator search, sharing, page loads or occupancy. Verus proves the
production count bound. Here the signed counterexample explains its need.
Rust witnesses: crates/worth-ptree/tests/suite/folded.rs::lean_ordered_replacement_and_tie_vector and
crates/worth-value/tests/suite/exact_sum.rs::signed_cancellation_survives_every_bracketing replay the vectors below. -/
namespace Reduction

class Lawful (S : Type) where
  unit : S
  op : S → S → S
  left : ∀ a, op unit a = a
  right : ∀ a, op a unit = a
  assoc : ∀ a b c, op (op a b) c = op a (op b c)

open Lawful

structure Member where
  rank : Nat
  id : Nat
  deriving DecidableEq

def before (a b : Member) : Bool :=
  decide (a.rank < b.rank ∨ (a.rank = b.rank ∧ a.id < b.id))

theorem order_total (a b : Member) : before a b ∨ before b a ∨ a = b := by
  cases a; cases b
  simp [before]
  omega

inductive Tree (S : Type) where
  | leaf (run : List (Member × S))
  | join (l r : Tree S)

variable {S : Type}

def Tree.entries : Tree S → List (Member × S)
  | .leaf xs => xs
  | .join l r => l.entries ++ r.entries

def foldLeaves [Lawful S] (xs : List (Member × S)) : S :=
  xs.foldr (fun x acc => op x.2 acc) unit

def Tree.summary [Lawful S] : Tree S → S
  | .leaf xs => foldLeaves xs
  | .join l r => op l.summary r.summary

theorem fold_append [Lawful S] (xs ys : List (Member × S)) :
    foldLeaves (xs ++ ys) = op (foldLeaves xs) (foldLeaves ys) := by
  induction xs with
  | nil => simp [foldLeaves, left]
  | cons x xs ih => simp [foldLeaves, assoc] at *; rw [ih]

theorem summary_eq [Lawful S] (t : Tree S) : t.summary = foldLeaves t.entries := by
  induction t with
  | leaf => rfl
  | join l r hl hr => simp [Tree.entries, Tree.summary, hl, hr, fold_append]

theorem reduce_shape_independent [Lawful S] (t u : Tree S) (h : t.entries = u.entries) :
    t.summary = u.summary := by rw [summary_eq, summary_eq, h]

def Tree.keep (p : Member → Bool) : Tree S → Tree S
  | .leaf xs => .leaf (xs.filter fun x => p x.1)
  | .join l r => .join (l.keep p) (r.keep p)

theorem keep_entries (p : Member → Bool) (t : Tree S) :
    (t.keep p).entries = t.entries.filter (fun x => p x.1) := by
  induction t <;> simp_all [Tree.keep, Tree.entries]

abbrev Edit (S : Type) := Member × Option S

def Tree.write (t : Tree S) (e : Edit S) : Tree S :=
  let l := t.keep fun k => before k e.1
  let r := t.keep fun k => before e.1 k
  match e.2 with
  | none => .join l r
  | some s => .join l (.join (.leaf [(e.1,s)]) r)

def applyEdit (xs : List (Member × S)) (e : Edit S) :=
  (xs.filter fun x => before x.1 e.1) ++
    (e.2.toList.map fun s => (e.1,s)) ++ (xs.filter fun x => before e.1 x.1)

theorem edit_entries (t : Tree S) (es : List (Edit S)) :
    (es.foldl Tree.write t).entries = es.foldl applyEdit t.entries := by
  induction es generalizing t with
  | nil => rfl
  | cons e es ih =>
    simp only [List.foldl_cons, ih]
    cases e with
    | mk k v => cases v <;> simp [Tree.write, Tree.entries, keep_entries, applyEdit]

theorem reduce_edit_eq_cold [Lawful S] (t : Tree S) (es : List (Edit S)) :
    (es.foldl Tree.write t).summary = foldLeaves (es.foldl applyEdit t.entries) := by
  rw [summary_eq, edit_entries]

def maxSigned : Int := 2^63 - 1
def naiveAbsorbingAdd (a b : Option Int) : Option Int := do
  let x ← a
  let y ← b
  if -2^63 ≤ x+y ∧ x+y ≤ maxSigned then some (x+y) else none

theorem absorbing_signed_sum_not_assoc :
    ¬ (∀ a b c, naiveAbsorbingAdd (naiveAbsorbingAdd a b) c =
                   naiveAbsorbingAdd a (naiveAbsorbingAdd b c)) := by
  intro h
  exact (by decide : naiveAbsorbingAdd (naiveAbsorbingAdd (some maxSigned) (some 1)) (some (-1))
    ≠ naiveAbsorbingAdd (some maxSigned) (naiveAbsorbingAdd (some 1) (some (-1)))) (h _ _ _)

instance : Lawful (List Nat) where
  unit := []
  op := List.append
  left := by simp
  right := by simp
  assoc := by simp

def edits : List (Edit (List Nat)) :=
  [(⟨1,3⟩,some [3]), (⟨1,2⟩,some [2]), (⟨0,1⟩,some [1]),
   (⟨1,2⟩,none), (⟨2,2⟩,some [2]), (⟨1,3⟩,some [4])]

def reduction_vector : List Nat := [1,4,2]
def signed_vector : List Int := [9223372036854775807,1,-1,9223372036854775807]

-- Three leaves are strictly below the count bound.
def wideAdd (a b : Option Int) : Option Int := do
  let x ← a
  let y ← b
  some (x + y)

theorem vectors :
    (edits.foldl Tree.write (.leaf [])).summary = reduction_vector ∧
    [maxSigned,1,-1] ++ (wideAdd (wideAdd (some maxSigned) (some 1)) (some (-1))).toList = signed_vector := by decide
end Reduction
