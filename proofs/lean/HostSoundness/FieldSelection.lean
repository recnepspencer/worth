/- Assumptions & Code-Path Map
System guarantee: coarsen_covers, coarsen_adds_no_output and coarsen_order_free
cover one table, pointwise in its columns. The row address is forgotten only
for authored reads. Output coordinates retain their subject. Presence includes
the row's disclosure. BTreeSet membership is modeled extensionally by Bool.
crates/worth-relational/src/selection.rs::FieldSelection::union combines
authored fields. crates/worth-relational/src/readings/recorded/session.rs::ReadSession::observe
and ReadSession::include merge the rows, independently retaining Output and
Table.outputs. The empty, narrowing, dropped-output and extra-output mutants
break these rules. The 65536-unit decision, encoded order, region geometry,
and authorization of the observations are outside this algebra.
Rust witnesses:
  crates/worth-relational/tests/suite/readings.rs::presence_whole_and_explicit_outputs_survive_union_in_either_order
  crates/worth-query-host/tests/suite/footprint_memo/selection/warehouse_probes.rs::boundary_union_survives_reopen_in_both_orders
-/
namespace FieldSelection

inductive Selection where
  | whole
  | fields (contains : Nat → Bool)

inductive Column where
  | presence
  | authored (field : Nat)
  | output (coordinate : Nat)
  | region

structure Evidence where
  selection : Selection
  outputs : Nat → Bool
  probed : Bool

def empty : Evidence := ⟨.fields (fun _ => false), fun _ => false, false⟩

def observes (e : Evidence) : Column → Bool
  | .presence => true
  | .authored i => match e.selection with
    | .whole => true
    | .fields contains => contains i
  | .output i => e.outputs i
  | .region => e.probed

def union (a b : Evidence) : Evidence :=
  let fields := match a.selection, b.selection with
    | .whole, _ => Selection.whole
    | _, .whole => Selection.whole
    | .fields f, .fields g => Selection.fields (fun i => f i || g i)
  ⟨fields, fun i => a.outputs i || b.outputs i, a.probed || b.probed⟩

theorem empty_observes_presence_only (c : Column) :
    observes empty c = true ↔ c = .presence := by
  cases c <;> simp [observes, empty]

theorem union_covers (a b : Evidence) (c : Column) :
    observes (union a b) c = (observes a c || observes b c) := by
  cases c <;> simp [observes, union]
  cases a.selection <;> cases b.selection <;> simp

-- Nonempty categories only. No evidence at all observes no presence.
def coarsen (xs : List Evidence) (c : Column) : Bool :=
  !xs.isEmpty && observes (xs.foldr union empty) c

theorem coarsen_covers (xs : List Evidence) (c : Column) :
    coarsen xs c = true ↔ ∃ x ∈ xs, observes x c = true := by
  have fold (ys : List Evidence) :
      observes (ys.foldr union empty) c = true ↔
        (∃ y ∈ ys, observes y c = true) ∨ c = .presence := by
    induction ys with
    | nil => simp [empty_observes_presence_only]
    | cons x ys ih => simp [union_covers, ih, or_assoc]
  cases xs with
  | nil => simp [coarsen]
  | cons x xs =>
    simp only [coarsen, List.isEmpty_cons, Bool.not_false, Bool.true_and, fold]
    exact or_iff_left_of_imp fun h => ⟨x, by simp, by rw [h]; rfl⟩

theorem coarsen_adds_no_output (xs : List Evidence) (i : Nat) :
    coarsen xs (.output i) = true ↔ ∃ x ∈ xs, x.outputs i = true :=
  coarsen_covers xs (.output i)

theorem coarsen_order_free (xs ys : List Evidence) (h : xs.Perm ys) :
    coarsen xs = coarsen ys := by
  funext c
  apply Bool.eq_iff_iff.mpr
  simp only [coarsen_covers, h.mem_iff]

end FieldSelection
