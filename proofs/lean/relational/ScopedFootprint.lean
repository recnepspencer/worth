/- Assumptions & Code-Path Map
System guarantee. Scoped spatial footprints order two ranked producers only
when their scopes may share a point. scoped_disjoint_scopes_never_overlap:
distinct scopes never cover, whatever their boxes. same_scope_is_box_cover
and unscoped_conservative_with_scoped: a shared scope, or an unscoped side,
reduces to the common-point box test of FootprintDag.multi_box_cover_sound,
so a real dependency is never dropped. coalesce_preserves_box_cover: any
sequence of pair merges into hulls, followed by any canonical reordering
or duplicate removal, leaves every input box inside some output box.

Modeled Rust paths and assumptions.
* crates/worth-value/src/footprint/extent.rs Bounds::spatial maps a scope
  to the closed fourth axis [s, s] and no scope to [0, 2^64 - 1].
  Bounds::meets compares all four axes, so RankedFootprint::covers,
  crates/worth-value/src/footprint/overlap.rs footprint_edges (eight
  dominance dimensions) and the reverse lanes of
  crates/worth-relational/src/derived/wave/dag/index.rs Layer all use this
  one test. A scope is a u64 (here a Nat at most top); the wire codec
  admits nothing larger. Int models ordered coordinate keys.
* crates/worth-value/src/footprint/coalesce.rs coalesce replaces the box
  at the lower position by the hull of a pair and drops the other, which
  is one Merges.step; canonical sorts and deduplicates, which keeps every
  member. Nearest-pair selection only chooses which step runs, so the
  cover theorem holds for every choice. Validity of each input box is
  checked first in Footprint::referencing.
* crates/worth-value/tests/suite/footprint_coalescing.rs replays
  scopeVectors through covers and footprint_edges and checks the cover
  conclusion and the box limit on the compiled coalescing.
Unmodeled Rust paths. Float rounding (min and max are exact on finite
values), the nearest-pair cost, wire admission and index paging.

Rust witnesses:
  crates/worth-value/tests/suite/footprint_coalescing.rs::lean_scope_vectors_match_point_and_batch_coverage
-/
import FootprintDag

namespace ScopedFootprint
open FootprintDag

def top : Int := 18446744073709551615

def scopeAxis : Option Nat → Int × Int
  | none => (0, top)
  | some s => (s, s)

-- One posted lane: three box axes and the scope axis.
structure Lane where
  box : Region
  scope : Int × Int

def lift (s : Option Nat) (b : Region) : Lane := ⟨b, scopeAxis s⟩

def axisMeets (p q : Int × Int) : Bool := decide (p.1 ≤ q.2) && decide (q.1 ≤ p.2)

def meets4 (a b : Lane) : Bool := meets a.box b.box && axisMeets a.scope b.scope

def scopedCovers (s : Option Nat) (xs : List Region) (t : Option Nat) (ys : List Region) :=
  (xs.map (lift s)).any fun a => (ys.map (lift t)).any fun b => meets4 a b

theorem any_and (xs ys : List Region) (k : Bool) :
    (xs.any fun a => ys.any fun b => meets a b && k) = (covers xs ys && k) := by
  cases k <;> simp [covers]

theorem scoped_cover_split (s t : Option Nat) (xs ys : List Region) :
    scopedCovers s xs t ys = (covers xs ys && axisMeets (scopeAxis s) (scopeAxis t)) := by
  unfold scopedCovers meets4 lift
  simp only [List.any_map, Function.comp_def]
  exact any_and xs ys _

theorem scoped_disjoint_scopes_never_overlap (a b : Nat) (xs ys : List Region) (h : a ≠ b) :
    scopedCovers (some a) xs (some b) ys = false := by
  have apart : axisMeets (scopeAxis (some a)) (scopeAxis (some b)) = false := by
    simp [axisMeets, scopeAxis]
    omega
  rw [scoped_cover_split, apart, Bool.and_false]

theorem same_scope_is_box_cover (s : Nat) (xs ys : List Region) :
    scopedCovers (some s) xs (some s) ys = covers xs ys := by
  rw [scoped_cover_split]
  simp [axisMeets, scopeAxis]

theorem unscoped_conservative_with_scoped (s : Nat) (xs ys : List Region)
    (h : (s : Int) ≤ top) :
    scopedCovers none xs (some s) ys = covers xs ys ∧
    scopedCovers (some s) xs none ys = covers xs ys := by
  have low : (0 : Int) ≤ s := Int.natCast_nonneg s
  rw [scoped_cover_split, scoped_cover_split]
  simp [axisMeets, scopeAxis, h, low]

def hull (a b : Region) : Region :=
  ⟨fun i => min (a.low i) (b.low i), fun i => max (a.high i) (b.high i)⟩

def Within (b c : Region) : Prop := ∀ i, c.low i ≤ b.low i ∧ b.high i ≤ c.high i

theorem within_trans {a b c : Region} (x : Within a b) (y : Within b c) : Within a c :=
  fun i => ⟨Int.le_trans (y i).1 (x i).1, Int.le_trans (x i).2 (y i).2⟩

-- The box at the lower position becomes the hull; the other leaves.
inductive Merges : List Region → List Region → Prop
  | done (xs : List Region) : Merges xs xs
  | step {ys : List Region} (pre mid post : List Region) (a b : Region) :
      Merges (pre ++ hull a b :: mid ++ post) ys →
      Merges (pre ++ a :: mid ++ b :: post) ys

theorem coalesce_preserves_box_cover {xs ys zs : List Region} (m : Merges xs ys)
    (canon : ∀ c ∈ ys, c ∈ zs) : ∀ b ∈ xs, ∃ c ∈ zs, Within b c := by
  induction m with
  | done xs =>
    exact fun b hb => ⟨b, canon b hb, fun _ => ⟨Int.le_refl _, Int.le_refl _⟩⟩
  | step pre mid post a b _ ih =>
    have big : ∀ x, Within x (hull a b) → ∃ c ∈ zs, Within x c := by
      intro x hx
      obtain ⟨c, hc, w⟩ := ih canon (hull a b) (by simp)
      exact ⟨c, hc, within_trans hx w⟩
    intro x hx
    simp only [List.mem_append, List.mem_cons] at hx
    rcases hx with (hx | rfl | hx) | rfl | hx
    · exact ih canon x (by simp [hx])
    · exact big x fun i => ⟨Int.min_le_left .., Int.le_max_left ..⟩
    · exact ih canon x (by simp [hx])
    · exact big x fun i => ⟨Int.min_le_right .., Int.le_max_right ..⟩
    · exact ih canon x (by simp [hx])

-- Each row: two scopes (-1 for none), one cube per side, the edge bit.
abbrev ScopeCase := Int × Int × Int × Int × Int × Int × Nat
def scopeVectors : List ScopeCase := [
  (1,2,0,10,0,10,0),
  (1,1,0,10,0,10,1),
  (-1,2,0,10,0,10,1),
  (2,-1,0,10,0,10,1),
  (-1,-1,0,10,0,10,1),
  (0,18446744073709551615,0,10,0,10,0),
  (-1,18446744073709551615,0,10,10,11,1),
  (3,3,0,10,11,12,0),
  (-1,3,0,10,11,12,0)]

def scopeOf (n : Int) : Option Nat := if n < 0 then none else some n.toNat

def checkScope (row : ScopeCase) : Bool :=
  let (s, t, a, b, c, d, expected) := row
  (scopedCovers (scopeOf s) [cube a b] (scopeOf t) [cube c d]).toNat == expected

theorem scope_conformance : scopeVectors.all checkScope = true := by decide

-- A merge that keeps only its first box loses the second.
theorem reachable :
    scopedCovers (some 1) [cube 0 10] (some 1) [cube 0 10] = true ∧
    ¬ Within (cube 9 10) (cube (-10) (-9)) := by
  refine ⟨by decide, fun h => ?_⟩
  have := (h 0).2
  simp [cube] at this

end ScopedFootprint
