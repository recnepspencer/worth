/-
Assumptions & Code-Path Map

* overlap_exact_implies_overlap_quantized_cells covers the closed bin
  comparisons in crates/worth-ptree/src/spatial.rs::Aabb::intersects and
  the enclosing BoxSummary::combine used by SpatialIndex::query_with_stats.
* Finite IEEE binary64 magnitude bits are ordered by absolute value.
  Represent a coordinate by those bits with its mathematical sign, both
  zeros at rank zero. This IEEE ordering is the abstraction boundary.
  crates/worth-ptree/src/spatial/coordinates.rs::Aabb::quantize checks finiteness and order before
  binning, and Aabb::new validates persisted bin ranges. The host calls it
  from crates/worth-query-settle/src/schema/spatial.rs::grid for both corners and probes.
* Mutants reverse negative order, coarsen bins, shrink the upper endpoint,
  or exclude contact. The vector is replayed by crates/worth-ptree/tests/suite/spatial.rs.
* Outside this model: grids of integer boxes, which refuse a quantized
  probe, Morton layout (never a
  rejection predicate), tree traversal, source disclosure and refinement.

Rust witnesses:
  crates/worth-ptree/tests/suite/spatial.rs::binary64_bins_match_the_lean_vector
-/
namespace SpatialGrid

def cell (rank : Int) : Int := 4503599627370496 + rank / 2048

abbrev Corner := Fin 3 → Int

def overlap (lo hi a b : Corner) : Prop :=
  ∀ i, lo i ≤ b i ∧ a i ≤ hi i

def covered (lo hi a b : Corner) : Prop :=
  ∀ i, cell (lo i) ≤ cell (b i) ∧ cell (a i) ≤ cell (hi i)

-- outerLo and outerHi may be the posting itself or any ancestor summary.
theorem overlap_exact_implies_overlap_quantized_cells
    (lo hi a b outerLo outerHi : Corner) (hit : overlap lo hi a b)
    (encloses : ∀ i, outerLo i ≤ cell (lo i) ∧ cell (hi i) ≤ outerHi i) :
    covered lo hi a b ∧
    overlap outerLo outerHi (cell ∘ a) (cell ∘ b) := by
  have posting : covered lo hi a b := by
    intro i
    have h := hit i
    unfold cell
    omega
  refine ⟨posting, ?_⟩
  intro i
  exact ⟨Int.le_trans (encloses i).1 (posting i).1,
    Int.le_trans (posting i).2 (encloses i).2⟩

def ranks : List Int := [-9218868437227405311, -4607182418800017409, -2049, -2048, -1, 0, 1, 2047, 2048, 4607182418800017408, 9218868437227405311]
def bins : List Int := [2199023255552, 2253998836940799, 4503599627370494, 4503599627370495, 4503599627370495, 4503599627370496, 4503599627370496, 4503599627370496, 4503599627370497, 6753200417800192, 9005000231485439]

theorem conforms : ranks.map cell = bins := by decide

end SpatialGrid
