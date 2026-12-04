import ReachabilityClosure.Insert
import ReachabilityClosure.Delete

/-!
# Executable transitions over pair lists

The closure and the edges as lists of pairs (`rel` reads one as a
relation), and the two transitions as computable functions the conformance
checker runs against the Rust kernel's trace:

* `insertStep C u v = C ++ candidates C u v` (`insertStep_closure`);
* `deleteStep E' C u v fuel = survivors ++ rederive`, where `rederive`
  iterates the re-derivation round `fuel` times from nothing. Every iterate
  is sound (`rederive_sound`); once one more round adds nothing
  (`settled`, decided by the checker) it is complete, so the step represents
  the graph without the edge (`deleteStep_closure`).
-/
namespace ReachabilityClosure

variable {V : Type} [DecidableEq V]

/-- The relation a pair list holds. -/
def rel (l : List (V × V)) : Graph V := fun a b => (a, b) ∈ l

/-- `u` and every entity the closure says reaches it. -/
def sources (C : List (V × V)) (u : V) : List V :=
  u :: (C.filter (fun p => decide (p.2 = u))).map Prod.fst

/-- `v` and every entity the closure says it reaches. -/
def targets (C : List (V × V)) (v : V) : List V :=
  v :: (C.filter (fun p => decide (p.1 = v))).map Prod.snd

/-- The candidate product `Through C u v`, as a list. -/
def candidates (C : List (V × V)) (u v : V) : List (V × V) :=
  (sources C u).flatMap (fun x => (targets C v).map (fun y => (x, y)))

theorem mem_sources {C : List (V × V)} {u x : V} :
    x ∈ sources C u ↔ x = u ∨ (x, u) ∈ C := by
  simp only [sources, List.mem_cons, List.mem_map, List.mem_filter, decide_eq_true_eq]
  constructor
  · rintro (h | ⟨⟨a, b⟩, ⟨mem, hb⟩, rfl⟩)
    · exact Or.inl h
    · simp only at hb
      subst hb
      exact Or.inr mem
  · rintro (h | h)
    · exact Or.inl h
    · exact Or.inr ⟨(x, u), ⟨h, rfl⟩, rfl⟩

theorem mem_targets {C : List (V × V)} {v y : V} :
    y ∈ targets C v ↔ y = v ∨ (v, y) ∈ C := by
  simp only [targets, List.mem_cons, List.mem_map, List.mem_filter, decide_eq_true_eq]
  constructor
  · rintro (h | ⟨⟨a, b⟩, ⟨mem, ha⟩, rfl⟩)
    · exact Or.inl h
    · simp only at ha
      subst ha
      exact Or.inr mem
  · rintro (h | h)
    · exact Or.inl h
    · exact Or.inr ⟨(v, y), ⟨h, rfl⟩, rfl⟩

theorem mem_candidates {C : List (V × V)} {u v x y : V} :
    (x, y) ∈ candidates C u v ↔ Through (rel C) u v x y := by
  simp only [candidates, List.mem_flatMap, List.mem_map, Prod.mk.injEq]
  constructor
  · rintro ⟨a, ha, b, hb, rfl, rfl⟩
    exact ⟨mem_sources.mp ha, mem_targets.mp hb⟩
  · rintro ⟨hx, hy⟩
    exact ⟨x, mem_sources.mpr hx, y, mem_targets.mpr hy, rfl, rfl⟩

def insertStep (C : List (V × V)) (u v : V) : List (V × V) :=
  C ++ candidates C u v

/-- `insertStep_closure`: inserting `u -> v` keeps `closure = reach(graph)`. -/
theorem insertStep_closure {C : List (V × V)} {E : Graph V} {u v : V}
    (hC : Represents (rel C) E) : Represents (rel (insertStep C u v)) (addEdge E u v) := by
  intro x y
  have h := insert_closure (u := u) (v := v) hC x y
  simp only [rel, insertStep, List.mem_append] at h ⊢
  rw [mem_candidates]
  exact h

/-- Closure pairs outside the candidate product. -/
def survivors (C : List (V × V)) (u v : V) : List (V × V) :=
  C.filter (fun p => decide (p ∉ candidates C u v))

/-- One re-derivation round: the candidates with a remaining edge to their
target, to a survivor of their target, or to one re-derived so far. -/
def round (E' K S R : List (V × V)) : List (V × V) :=
  K.filter fun p => E'.any fun e =>
    decide (e.1 = p.1) && (decide (e.2 = p.2) || decide ((e.2, p.2) ∈ S) || decide ((e.2, p.2) ∈ R))

def iterate {α : Type} (f : List α → List α) : Nat → List α
  | 0 => []
  | n + 1 => f (iterate f n)

def rederive (E' C : List (V × V)) (u v : V) (fuel : Nat) : List (V × V) :=
  iterate (round E' (candidates C u v) (survivors C u v)) fuel

def deleteStep (E' C : List (V × V)) (u v : V) (fuel : Nat) : List (V × V) :=
  survivors C u v ++ rederive E' C u v fuel

/-- One more round adds nothing: the iterate is a fixed point. -/
def settled (E' C : List (V × V)) (u v : V) (fuel : Nat) : Bool :=
  (round E' (candidates C u v) (survivors C u v) (rederive E' C u v fuel)).all
    fun p => decide (p ∈ rederive E' C u v fuel)

theorem mem_survivors {C : List (V × V)} {u v x y : V} :
    (x, y) ∈ survivors C u v ↔ Survives (rel C) u v x y := by
  simp only [survivors, List.mem_filter, decide_eq_true_eq, Survives, rel]
  rw [mem_candidates]

theorem mem_round {E' K S R : List (V × V)} {x y : V} :
    (x, y) ∈ round E' K S R ↔ (x, y) ∈ K ∧
      ∃ z, (x, z) ∈ E' ∧ (z = y ∨ (z, y) ∈ S ∨ (z, y) ∈ R) := by
  simp only [round, List.mem_filter, List.any_eq_true, Bool.and_eq_true, Bool.or_eq_true,
    decide_eq_true_eq]
  constructor
  · rintro ⟨hk, ⟨a, b⟩, he, ha, hb⟩
    simp only at ha hb
    subst ha
    exact ⟨hk, b, he, by rcases hb with (h | h) | h <;> simp_all⟩
  · rintro ⟨hk, z, he, hz⟩
    exact ⟨hk, (x, z), he, rfl, by rcases hz with h | h | h <;> simp_all⟩

/-- `rederive_sound`: every iterate holds only re-derived candidates. -/
theorem rederive_sound {E' C : List (V × V)} {E : Graph V} {u v : V}
    (hE' : ∀ a b, (a, b) ∈ E' ↔ removeEdge E u v a b) :
    ∀ fuel x y, (x, y) ∈ rederive E' C u v fuel →
      Rederived (rel C) u v (removeEdge E u v) x y := by
  intro fuel
  induction fuel with
  | zero => intro x y h; simp [rederive, iterate] at h
  | succ n ih =>
    intro x y h
    simp only [rederive, iterate] at h
    obtain ⟨hk, z, he, hz⟩ := mem_round.mp h
    have k := mem_candidates.mp hk
    have e := (hE' x z).mp he
    rcases hz with rfl | hs | hr
    · exact Rederived.direct k e
    · exact Rederived.survivor k e (mem_survivors.mp hs)
    · exact Rederived.chain k e (ih z y hr)

/-- A settled iterate holds every re-derived candidate. -/
theorem rederive_complete {E' C : List (V × V)} {E : Graph V} {u v : V} {fuel : Nat}
    (hE' : ∀ a b, (a, b) ∈ E' ↔ removeEdge E u v a b)
    (done : settled E' C u v fuel = true) {x y : V}
    (h : Rederived (rel C) u v (removeEdge E u v) x y) :
    (x, y) ∈ rederive E' C u v fuel := by
  have closed : ∀ p, p ∈ round E' (candidates C u v) (survivors C u v)
      (rederive E' C u v fuel) → p ∈ rederive E' C u v fuel := by
    intro p hp
    have := List.all_eq_true.mp done p hp
    simpa using this
  induction h with
  | @direct a b k e =>
    exact closed _ (mem_round.mpr ⟨mem_candidates.mpr k, b, (hE' a b).mpr e, Or.inl rfl⟩)
  | @survivor a z b k e s =>
    exact closed _ (mem_round.mpr
      ⟨mem_candidates.mpr k, z, (hE' a z).mpr e, Or.inr (Or.inl (mem_survivors.mpr s))⟩)
  | @chain a z b k e _ ih =>
    exact closed _ (mem_round.mpr ⟨mem_candidates.mpr k, z, (hE' a z).mpr e, Or.inr (Or.inr ih)⟩)

/-- `deleteStep_closure`: a settled delete-and-rederive step keeps
`closure = reach(graph)` with the edge removed, cycles included. -/
theorem deleteStep_closure {E' C : List (V × V)} {E : Graph V} {u v : V} {fuel : Nat}
    (hC : Represents (rel C) E)
    (hE' : ∀ a b, (a, b) ∈ E' ↔ removeEdge E u v a b)
    (done : settled E' C u v fuel = true) :
    Represents (rel (deleteStep E' C u v fuel)) (removeEdge E u v) := by
  intro x y
  rw [← delete_closure hC x y]
  simp only [rel, deleteStep, List.mem_append]
  constructor
  · rintro (s | r)
    · exact Or.inl (mem_survivors.mp s)
    · exact Or.inr (rederive_sound hE' fuel x y r)
  · rintro (s | r)
    · exact Or.inl (mem_survivors.mpr s)
    · exact Or.inr (rederive_complete hE' done r)

end ReachabilityClosure
