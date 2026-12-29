/-
Why the maintained closure index of `worth-authz` stays exactly the
transitive reachability of its edges, and why a reachable deny dominates.

The index (`crates/worth-authz/src/closure/maintain.rs`) applies a delta in two
steps, modelled here one theorem each:

* `rederive_exact`: dropping edges recomputes only the *affected* sources, the
  tail of each dropped edge and everything that reached it; every other
  source keeps its closure row, which is still exact.
* `close_over_edge_exact`: a fresh edge `u -> v` adds every pair from
  `{u} ∪ reaching(u)` to `{v} ∪ reachable_from(v)`, skipping sources that
  already reach `v` (the production pruning).

Deny dominance (`crates/worth-authz/src/rebac/tally.rs`, `Tally::decide`) is
`deny_dominates` and, through an exact membership closure,
`transitive_deny_dominates`. The deny-aware early exit that skips the rest of
the walk is proved equivalent in the sibling `RebacEarlyExit.lean`.

Conformance: `closureVector` is the closure the Rust suite
(`crates/worth-authz/tests/suite/lean_conformance.rs`) must find in a
`ClosureIndex` built from `fixtureEdges` and then given the delta
`fixtureDropped`/`fixtureFresh`; `closure_vector` proves the executable model
computes the same list from the post-delta edges, and `apply_delta_exact` proves
the maintained result equals that fresh closure.
-/

/- Assumptions & Code-Path Map
System guarantee: after any delta the maintained closure equals the fresh
transitive closure of the edges (`apply_delta_exact`), any two exact closures
decide alike (`exact_closures_decide_alike`), and a deny reached through
membership dominates (`transitive_deny_dominates`).

Assumptions:
  A1 Dropped edges rederive exactly the affected sources:
     `ClosureIndex::sources_through` and `rederive`
     (crates/worth-authz/src/closure/maintain.rs).
  A2 A fresh edge closes over reaching sources with production's pruning:
     `ClosureIndex::close_over_edge` (crates/worth-authz/src/closure/maintain.rs).
  A3 Deny, else allow, else not granted: `Tally::decide`
     (crates/worth-authz/src/rebac/tally.rs).
  Reachability: `closure_vector`, `diamond_survives_one_revocation` and
  `diamond_falls_with_both_revocations` are concrete deltas; the Quint model
  proofs/quint/Rebac.qnt witnesses a diamond revocation decided by a deny.

Modeled Rust paths: crates/worth-authz/src/closure/maintain.rs
  (ClosureIndex::apply rederive branch), crates/worth-authz/src/closure/index.rs
  (reachable_from, reaching), crates/worth-authz/src/rebac/tally.rs
  (Tally::decide), crates/worth-authz/src/rebac/authorizer.rs (groups_of with a
  closure).

Unmodeled Rust paths: the rebuild branch over the rederive budget
  (ClosureIndex::rebuild), edge multiplicity and refused deltas
  (crates/worth-authz/src/closure/delta.rs,
  crates/worth-authz/tests/suite/closure_maintenance.rs), traversal without a
  closure (crates/worth-authz/src/rebac/traversal.rs), inheritance closures over
  resource hierarchies.

Rust witnesses:
  crates/worth-authz/tests/suite/lean_conformance.rs::closure_after_the_lean_delta_matches_closure_vector
  crates/worth-authz/tests/suite/closure_maintenance.rs::an_over_budget_delta_rebuilds_to_the_same_closure_as_rederiving
  crates/worth-authz/tests/suite/closure_maintenance.rs::a_parallel_edge_keeps_reach_until_its_last_occurrence_goes
  crates/worth-authz/tests/suite/closure_maintenance.rs::removing_an_absent_edge_refuses_the_whole_delta_unchanged
-/

namespace RebacReachability

abbrev Edge := Nat × Nat

/-- Paths of one or more edges. -/
inductive Reach (E : List Edge) : Nat → Nat → Prop
  | edge {a b : Nat} : (a, b) ∈ E → Reach E a b
  | trans {a b c : Nat} : Reach E a b → (b, c) ∈ E → Reach E a c

/-- A closure `C` is exact for `E` when it holds precisely the reachable pairs. -/
def Exact (E : List Edge) (C : Nat → Nat → Prop) : Prop :=
  ∀ a b, C a b ↔ Reach E a b

theorem Reach.concat {E : List Edge} {a b c : Nat} (first : Reach E a b) (second : Reach E b c) :
    Reach E a c := by
  induction second with
  | edge hmem => exact Reach.trans first hmem
  | trans _ hmem ih => exact Reach.trans ih hmem

theorem Reach.mono {E E' : List Edge} (sub : ∀ e, e ∈ E → e ∈ E') {a b : Nat}
    (path : Reach E a b) : Reach E' a b := by
  induction path with
  | edge hmem => exact Reach.edge (sub _ hmem)
  | trans _ hmem ih => exact Reach.trans ih (sub _ hmem)

/-! ## Delete-and-rederive -/

/-- The sources a removal can affect: the tail of every dropped edge, and every
source that reached such a tail. -/
def Affected (E E' : List Edge) (C : Nat → Nat → Prop) (a : Nat) : Prop :=
  ∃ u v, (u, v) ∈ E ∧ (u, v) ∉ E' ∧ (a = u ∨ C a u)

/-- The closure after removal: affected sources are walked afresh over the
remaining edges; every other source keeps its row. -/
def rederive (E E' : List Edge) (C : Nat → Nat → Prop) (a b : Nat) : Prop :=
  (Affected E E' C a ∧ Reach E' a b) ∨ (¬ Affected E E' C a ∧ C a b)

/-- An unaffected source reaches the same entities before and after. -/
theorem unaffected_reach_unchanged {E E' : List Edge} {C : Nat → Nat → Prop}
    (exact : Exact E C) (sub : ∀ e, e ∈ E' → e ∈ E) {a : Nat}
    (clear : ¬ Affected E E' C a) {b : Nat} : Reach E a b ↔ Reach E' a b := by
  constructor
  · intro path
    induction path with
    | @edge y hmem =>
      by_cases kept : (a, y) ∈ E'
      · exact Reach.edge kept
      · exact absurd ⟨a, y, hmem, kept, Or.inl rfl⟩ clear
    | @trans y z first hmem ih =>
      by_cases kept : (y, z) ∈ E'
      · exact Reach.trans ih kept
      · exact absurd ⟨y, z, hmem, kept, Or.inr ((exact a y).mpr first)⟩ clear
  · exact Reach.mono sub

theorem rederive_exact {E E' : List Edge} {C : Nat → Nat → Prop}
    (exact : Exact E C) (sub : ∀ e, e ∈ E' → e ∈ E) : Exact E' (rederive E E' C) := by
  intro a b
  by_cases affected : Affected E E' C a
  · simp only [rederive, affected, true_and, not_true_eq_false, false_and, or_false]
  · simp only [rederive, affected, false_and, not_false_eq_true, true_and, false_or]
    exact (exact a b).trans (unaffected_reach_unchanged exact sub affected)

/-! ## Incremental closure over a fresh edge -/

/-- Every source reaching `u` (and `u`) gains every target `v` reaches (and `v`). -/
def closeOver (C : Nat → Nat → Prop) (u v a b : Nat) : Prop :=
  C a b ∨ ((a = u ∨ C a u) ∧ (b = v ∨ C v b))

theorem close_over_exact {E : List Edge} {C : Nat → Nat → Prop} (exact : Exact E C)
    (u v : Nat) : Exact ((u, v) :: E) (closeOver C u v) := by
  have grow : ∀ e, e ∈ E → e ∈ (u, v) :: E := fun _ h => List.mem_cons_of_mem _ h
  have new_edge : (u, v) ∈ (u, v) :: E := List.mem_cons_self
  intro a b
  constructor
  · rintro (old | ⟨source, target⟩)
    · exact Reach.mono grow ((exact a b).mp old)
    · have to_v : Reach ((u, v) :: E) a v := by
        rcases source with rfl | reaches
        · exact Reach.edge new_edge
        · exact Reach.trans (Reach.mono grow ((exact a u).mp reaches)) new_edge
      rcases target with rfl | reaches
      · exact to_v
      · exact to_v.concat (Reach.mono grow ((exact v b).mp reaches))
  · intro path
    induction path with
    | @edge y hmem =>
      rcases List.mem_cons.mp hmem with same | old
      · cases same
        exact Or.inr ⟨Or.inl rfl, Or.inl rfl⟩
      · exact Or.inl ((exact a y).mpr (Reach.edge old))
    | @trans y z _ hmem ih =>
      rcases List.mem_cons.mp hmem with same | old
      · cases same
        rcases ih with reaches | ⟨source, _⟩
        · exact Or.inr ⟨Or.inr reaches, Or.inl rfl⟩
        · exact Or.inr ⟨source, Or.inl rfl⟩
      · rcases ih with reaches | ⟨source, target⟩
        · exact Or.inl ((exact a z).mpr (Reach.trans ((exact a y).mp reaches) old))
        · refine Or.inr ⟨source, Or.inr ((exact v z).mpr ?_)⟩
          rcases target with rfl | reaches
          · exact Reach.edge old
          · exact Reach.trans ((exact v y).mp reaches) old

/-- Production skips a source that already reaches `v`: it gains nothing. -/
def closeOverPruned (C : Nat → Nat → Prop) (u v a b : Nat) : Prop :=
  C a b ∨ ((a = u ∨ C a u) ∧ ¬ C a v ∧ (b = v ∨ C v b))

theorem pruned_agrees {E : List Edge} {C : Nat → Nat → Prop} (exact : Exact E C)
    (u v a b : Nat) : closeOverPruned C u v a b ↔ closeOver C u v a b := by
  constructor
  · rintro (old | ⟨source, _, target⟩)
    · exact Or.inl old
    · exact Or.inr ⟨source, target⟩
  · rintro (old | ⟨source, target⟩)
    · exact Or.inl old
    · by_cases reached : C a v
      · refine Or.inl ?_
        rcases target with rfl | reaches
        · exact reached
        · exact (exact a b).mpr (((exact a v).mp reached).concat ((exact v b).mp reaches))
      · exact Or.inr ⟨source, reached, target⟩

theorem close_over_edge_exact {E : List Edge} {C : Nat → Nat → Prop} (exact : Exact E C)
    (u v : Nat) : Exact ((u, v) :: E) (closeOverPruned C u v) :=
  fun a b => (pruned_agrees exact u v a b).trans (close_over_exact exact u v a b)

/-- Fresh edges closed over one at a time, last first. -/
def closeOverAll (C : Nat → Nat → Prop) : List Edge → Nat → Nat → Prop
  | [] => C
  | (u, v) :: rest => closeOverPruned (closeOverAll C rest) u v

theorem close_over_all_exact {E : List Edge} {C : Nat → Nat → Prop} (exact : Exact E C) :
    ∀ fresh : List Edge, Exact (fresh ++ E) (closeOverAll C fresh)
  | [] => exact
  | (u, v) :: rest => close_over_edge_exact (close_over_all_exact exact rest) u v

/-- A whole delta, as `ClosureIndex::apply` runs it: rederive the sources the
dropped edges affected, then close over every fresh edge. The result is the
exact closure of the new edges, so it equals a fresh rebuild. -/
theorem apply_delta_exact {E E' : List Edge} {C : Nat → Nat → Prop} (exact : Exact E C)
    (sub : ∀ e, e ∈ E' → e ∈ E) (fresh : List Edge) :
    Exact (fresh ++ E') (closeOverAll (rederive E E' C) fresh) :=
  close_over_all_exact (rederive_exact exact sub) fresh

/-! ## Executable reachability, for conformance vectors -/

/-- Whether a path of one to `n` edges leads from `a` to `c`. -/
def reachWithin (E : List Edge) : Nat → Nat → Nat → Bool
  | 0, _, _ => false
  | n + 1, a, c =>
    E.any (fun e => decide (e = (a, c))) ||
      E.any (fun e => decide (e.2 = c) && reachWithin E n a e.1)

theorem reachWithin_sound {E : List Edge} {a : Nat} :
    ∀ {n c : Nat}, reachWithin E n a c = true → Reach E a c
  | 0, _, h => by simp [reachWithin] at h
  | n + 1, c, h => by
    simp only [reachWithin, Bool.or_eq_true, List.any_eq_true, decide_eq_true_eq,
      Bool.and_eq_true] at h
    rcases h with ⟨e, mem, same⟩ | ⟨⟨x, y⟩, mem, ends, rest⟩
    · subst same
      exact Reach.edge mem
    · simp only at ends
      subst ends
      exact Reach.trans (reachWithin_sound rest) mem

theorem reachWithin_complete {E : List Edge} {a c : Nat} (path : Reach E a c) :
    ∃ n, reachWithin E n a c = true := by
  induction path with
  | @edge b mem =>
    refine ⟨1, ?_⟩
    simp only [reachWithin, Bool.or_eq_true, List.any_eq_true, decide_eq_true_eq]
    exact Or.inl ⟨_, mem, rfl⟩
  | @trans b d _ mem ih =>
    obtain ⟨n, h⟩ := ih
    refine ⟨n + 1, ?_⟩
    simp only [reachWithin, Bool.or_eq_true, List.any_eq_true, decide_eq_true_eq,
      Bool.and_eq_true]
    exact Or.inr ⟨(b, d), mem, rfl, h⟩

/-! ## Deny dominance -/

inductive Decision where
  | allowed
  | denied
  | notGranted
  deriving DecidableEq, Repr

/-- One grant of one ability: its subject, its target, allow or deny. -/
structure Grant where
  subject : Nat
  target : Nat
  allow : Bool
  deriving DecidableEq, Repr

def applies (holds reaches : Nat → Bool) (g : Grant) : Bool :=
  holds g.subject && reaches g.target

/-- `Access::check`: a live deny held by a subject on a reaching target wins;
otherwise such an allow grants; otherwise nothing does. -/
def decision (holds reaches : Nat → Bool) (grants : List Grant) : Decision :=
  if grants.any (fun g => !g.allow && applies holds reaches g) then .denied
  else if grants.any (fun g => g.allow && applies holds reaches g) then .allowed
  else .notGranted

/-- A deny that applies decides the request, whatever allows also apply. -/
theorem deny_dominates {holds reaches : Nat → Bool} {grants : List Grant} {g : Grant}
    (mem : g ∈ grants) (deny : g.allow = false) (applied : applies holds reaches g = true) :
    decision holds reaches grants = .denied := by
  have found : grants.any (fun g => !g.allow && applies holds reaches g) = true :=
    List.any_eq_true.mpr ⟨g, mem, by simp [deny, applied]⟩
  simp [decision, found]

/-- The subjects of principal `p`: itself and every group its membership edges
reach, read from a closure exact for those edges. -/
def holdsVia (C : Nat → Nat → Bool) (p : Nat) (s : Nat) : Bool :=
  decide (s = p) || C p s

/-- A deny granted to any group `p` reaches through membership dominates every
allow, however the allow was reached. -/
theorem transitive_deny_dominates {M : List Edge} {C : Nat → Nat → Bool}
    (exact : ∀ a b, C a b = true ↔ Reach M a b) {p group : Nat} (member : Reach M p group)
    {reaches : Nat → Bool} {grants : List Grant} {target : Nat} (hit : reaches target = true)
    (mem : ⟨group, target, false⟩ ∈ grants) :
    decision (holdsVia C p) reaches grants = .denied := by
  refine deny_dominates mem rfl ?_
  simp [applies, holdsVia, hit, (exact p group).mpr member]

/-- Any two exact closures (a maintained index, a fresh traversal) decide alike. -/
theorem exact_closures_decide_alike {M : List Edge} {C₁ C₂ : Nat → Nat → Bool}
    (exact₁ : ∀ a b, C₁ a b = true ↔ Reach M a b) (exact₂ : ∀ a b, C₂ a b = true ↔ Reach M a b)
    (p : Nat) (reaches : Nat → Bool) (grants : List Grant) :
    decision (holdsVia C₁ p) reaches grants = decision (holdsVia C₂ p) reaches grants := by
  have same : C₁ = C₂ := by
    funext a b
    exact Bool.eq_iff_iff.mpr ((exact₁ a b).trans (exact₂ a b).symm)
  rw [same]

/-! ## Conformance fixture -/

/-- A diamond `1 -> {2, 3} -> 4` feeding a cycle `4 -> 5 -> 6 -> 4`. -/
def fixtureEdges : List Edge := [(1, 2), (1, 3), (2, 4), (3, 4), (4, 5), (5, 6), (6, 4)]

/-- The delta: drop one diamond arm and the cycle's closing edge, add `6 -> 1`. -/
def fixtureDropped : List Edge := [(2, 4), (6, 4)]
def fixtureFresh : List Edge := [(6, 1)]

def fixtureAfter : List Edge :=
  fixtureFresh ++ fixtureEdges.filter (fun e => !fixtureDropped.contains e)

def fixtureNodes : List Nat := [1, 2, 3, 4, 5, 6]

def closurePairs (E : List Edge) : List Edge :=
  fixtureNodes.flatMap fun a =>
    (fixtureNodes.filter fun b => reachWithin E fixtureNodes.length a b).map fun b => (a, b)

/-- `(from, to)` pairs of the closure after the delta, flattened. -/
def closureVector : Array Nat :=
  #[1,1, 1,2, 1,3, 1,4, 1,5, 1,6, 3,1, 3,2, 3,3, 3,4, 3,5, 3,6,
    4,1, 4,2, 4,3, 4,4, 4,5, 4,6, 5,1, 5,2, 5,3, 5,4, 5,5, 5,6,
    6,1, 6,2, 6,3, 6,4, 6,5, 6,6]

theorem closure_vector :
    (closurePairs fixtureAfter).flatMap (fun e => [e.1, e.2]) = closureVector.toList := by
  decide

/-- The surviving diamond arm keeps `1` reaching `4` once the other is dropped. -/
theorem diamond_survives_one_revocation :
    reachWithin [(1, 2), (1, 3), (3, 4)] 3 1 4 = true := by decide

theorem diamond_falls_with_both_revocations :
    reachWithin [(1, 2), (1, 3)] 3 1 4 = false := by decide

end RebacReachability
