/- Assumptions & Code-Path Map
System guarantees. fold_wellfounded uses the checked topological position.
fold_incremental_eq_cold proves extensional equality for a lawful monoid
and deterministic edge transform. It assumes total old and cold solutions of
their respective recurrences, a well-founded new graph and an update satisfying
refresh at every vertex. A hit requires equal projected rows AND equal answers
at every retained child. A miss must compute step on the new child answers.
It does not prove cache admission, existence of solutions, or that a sparse
store satisfies these premises. fold_eq_exploded requires edge maps to be
monoid homomorphisms. Sticky overflow followed by zero violates this premise.
Modeled Rust paths. crates/worth-relational/src/relation_fold.rs projects
a row into its node contribution and ordered lines. RelationFold::settle
uses the reverse Kahn order checked in
crates/worth-relational/src/kernel/mint_order.rs::check_order. A retained
line is one occurrence even when its target is shared. The cache and cold
answer are functions on node IDs, with absent nodes extended by empty rows.
Assumptions. Callbacks are pure, Eq is semantic, and a row hit implies equal
node contributions and ordered lines. The stale-child and dropped-line
mutants exercise these seams. The diamond and its edits are replayed below.
The host replays the same vector cold, reopened and edited.
Rust witnesses:
  crates/worth-query-open/tests/suite/stockroom/kits.rs::deep_diamond_defers_publication_until_all_work_succeeds_and_reuses_cold_answers
  crates/worth-relational/tests/suite/relation_fold.rs::diamond_counts_paths_but_evaluates_each_node_once
  crates/worth-relational/tests/suite/relation_fold.rs::seeded_dag_edits_match_cold_explosion_in_every_mode
Unmodeled. Discovery, encoding, access decisions (ReducedDisclosure), host
scheduling and the arithmetic of any particular user-supplied law. -/
import Reduction
namespace RelationFold
open Reduction Reduction.Lawful

variable {S : Type}
structure Row (S : Type) where
  base : S
  lines : List (Nat × Nat) -- (weight, child) in line order
  deriving DecidableEq

abbrev Graph (S : Type) := Nat → Row S

def child (g : Graph S) (c v : Nat) := ∃ w, (w,c) ∈ (g v).lines

theorem fold_wellfounded (g : Graph S) (rank : Nat → Nat)
    (h : ∀ c v, child g c v → rank c < rank v) : WellFounded (child g) :=
  Subrelation.wf (fun {c v} => h c v) (measure rank).wf

variable [Lawful S]

def total (xs : List S) : S := xs.foldr op unit

def step (edge : Nat → S → S) (r : Row S) (values : Nat → S) : S :=
  op r.base (total (r.lines.map fun l => edge l.1 (values l.2)))

def refresh [DecidableEq S] (edge : Nat → S → S) (before after : Row S)
    (old next : Nat → S) (v : Nat) : S :=
  if before = after ∧ ∀ l ∈ after.lines, old l.2 = next l.2 then old v
  else step edge after next

theorem fold_incremental_eq_cold [DecidableEq S] (edge : Nat → S → S)
    (before after : Graph S) (old next cold : Nat → S)
    (wf : WellFounded (child after))
    (prior : ∀ v, old v = step edge (before v) old)
    (update : ∀ v, next v = refresh edge (before v) (after v) old next v)
    (fresh : ∀ v, cold v = step edge (after v) cold) : next = cold := by
  funext v
  induction v using wf.induction with
  | h v ih =>
    have same : next v = step edge (after v) next := by
      rw [update, refresh]
      split
      · rename_i hit
        rw [prior v, hit.1]
        unfold step
        congr 2
        exact List.map_congr_left fun l hl => by rw [hit.2 l hl]
      · rfl
    rw [same, fresh v]
    unfold step
    congr 2
    exact List.map_congr_left fun l hl => by rw [ih l.2 ⟨l.1,hl⟩]

def explode (edge : Nat → S → S) (r : Row S) (paths : Nat → List S) :=
  r.base :: r.lines.flatMap fun l => (paths l.2).map (edge l.1)

private theorem append_total (a b : List S) :
    total (a ++ b) = op (total a) (total b) := by
  induction a <;> simp_all [total, left, assoc]

theorem fold_eq_exploded (edge : Nat → S → S) (g : Graph S)
    (values : Nat → S) (paths : Nat → List S) (wf : WellFounded (child g))
    (zero : ∀ w, edge w unit = unit)
    (dist : ∀ w a b, edge w (op a b) = op (edge w a) (edge w b))
    (fold : ∀ v, values v = step edge (g v) values)
    (expanded : ∀ v, paths v = explode edge (g v) paths) :
    ∀ v, values v = total (paths v) := by
  have mapped (w : Nat) (xs : List S) : total (xs.map (edge w)) = edge w (total xs) := by
    induction xs <;> simp_all only [List.map_nil, List.map_cons, total, List.foldr_nil,
      List.foldr_cons]
  intro v
  induction v using wf.induction with
  | h v ih =>
    rw [fold v, expanded v, step, explode]
    change op _ _ = op _ (total _)
    congr 1
    generalize he : (g v).lines = ls
    have members : ∀ l ∈ ls, child g l.2 v := fun l hl => ⟨l.1, by rw [he]; exact hl⟩
    clear he
    induction ls with
    | nil => rfl
    | cons l ls tail =>
      rw [List.map_cons, List.flatMap_cons, append_total, mapped, ← ih _ (members l (by simp))]
      exact congrArg (op _) (tail fun x hx => members x (by simp [hx]))

-- A poisoned subtotal stays poisoned even when the next line has quantity zero.
def bounded (n : Nat) : Option Nat := if n ≤ 255 then some n else none
def plus (a b : Option Nat) := a.bind fun x => b.bind fun y => bounded (x+y)
def scale (w : Nat) (a : Option Nat) := a.bind fun x => bounded (w*x)
theorem saturating_zero_breaks_distribution :
    scale 0 (plus (some 255) (some 1)) ≠ plus (scale 0 (some 255)) (scale 0 (some 1)) := by decide

instance : Lawful Nat where
  unit := 0
  op := Nat.add
  left := Nat.zero_add
  right := Nat.add_zero
  assoc := Nat.add_assoc

def diamond (leaf : Nat) : Graph Nat
  | 0 => ⟨0, [(2,1),(3,2)]⟩
  | 1 => ⟨0, [(5,3)]⟩
  | 2 => ⟨0, [(7,3)]⟩
  | _ => ⟨leaf, []⟩

def eval (g : Graph Nat) : Nat → Nat → Nat
  | 0 => fun _ => 0
  | n+1 => fun v => step Nat.mul (g v) (eval g n)

def edit (a b : Nat) : Nat → Nat → Nat
  | 0 => fun _ => 0
  | n+1 => fun v => refresh Nat.mul (diamond a v) (diamond b v) (eval (diamond a) 3) (edit a b n) v

def fold_vector : List Nat := [31, 31, 62, 0]
theorem vectors :
    [eval (diamond 1) 3 0, edit 1 1 3 0, edit 1 2 3 0, edit 2 0 3 0] = fold_vector := by decide
end RelationFold
