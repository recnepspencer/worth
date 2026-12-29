/-
Assumptions & Code-Path Map

* cover_never_misses: when a row's image lies in a watched region, every
  summary above that region admits the image. search_finds_every_region
  follows: a descent that skips refused subtrees finds exactly the regions a
  change crosses.
  cover, join and mayEnter model
  crates/worth-relational/src/regions/cover.rs::RowCover, and holds and
  crosses model crates/worth-relational/src/regions.rs. search models
  crates/worth-ptree/src/region.rs::RegionIndex::crossed, whose wide nodes are
  nested joins here: join is associative on these fields.
* A lane is its rank in the order Lane derives, so first and last bound a
  subtree. A key is the rank of its ordered bytes. Coordinates are integers,
  since binary64 corners compare as their signed magnitudes (SpatialGrid).
* An empty partition key (none) is a grid without one. Its regions sort by
  first coordinate and no test of the key applies.
* The vector is replayed by
  crates/worth-relational/tests/suite/producer_fences/region_covers.rs, over
  enough regions that the index has more than one level.
* Unmodeled: predecessor subtrees (they only narrow holds), the tie at a
  first key's winner (RegionCrossing), and tree balancing.

Rust witnesses:
  crates/worth-relational/tests/suite/producer_fences/region_covers.rs::a_moved_row_runs_exactly_the_producers_the_model_crosses
-/
namespace RegionCover

structure Box where
  lo : Fin 3 → Int
  hi : Fin 3 → Int

def meets (a b : Box) : Bool :=
  decide (∀ i, a.lo i ≤ b.hi i ∧ b.lo i ≤ a.hi i)

/-- Where an index posts a row. -/
inductive At where
  | box (key : Option Nat) (area : Box)
  | interval (low high : Nat)
  | key (at_ : Nat)
  | keys (all : List Nat)

structure Image where
  lane : Nat
  rank : Nat
  at_ : At

/-- What a probe asked for. -/
inductive Extent where
  | box (key : Option Nat) (area : Box)
  | point (at_ : Nat)
  | keys (low high : Nat)
  | gap (low : Nat) (high : Option Nat)

structure Region where
  lane : Nat
  limit : Nat
  extent : Extent

def upTo (high : Option Nat) (k : Nat) : Bool := high.all fun h => decide (k ≤ h)

def inside : At → Extent → Bool
  | .box k area, .box k' asked => decide (k = k') && meets asked area
  | .interval low high, .point p => decide (low ≤ p) && decide (p ≤ high)
  | .key k, .gap low high => decide (low ≤ k) && upTo high k
  | .keys ks, .keys low high => ks.any fun k => decide (low ≤ k) && decide (k ≤ high)
  | _, _ => false

def holds (i : Image) (r : Region) : Bool :=
  decide (i.lane = r.lane) && decide (i.rank ≤ r.limit) && inside i.at_ r.extent

structure Cover where
  first : Nat
  last : Nat
  limit : Nat
  low : Nat
  high : Option Nat
  area : Option Box

def span : Extent → Nat × Option Nat × Option Box
  | .box (some k) area => (k, some k, some area)
  | .box none area => ((area.lo 0).toNat, none, some area)
  | .point p => (p, some p, none)
  | .keys low high => (low, some high, none)
  | .gap low high => (low, high, none)

def cover (r : Region) : Cover :=
  let (low, high, area) := span r.extent
  { first := r.lane, last := r.lane, limit := r.limit, low, high, area }

def hull (a b : Box) : Box :=
  ⟨fun i => min (a.lo i) (b.lo i), fun i => max (a.hi i) (b.hi i)⟩

def joinArea : Option Box → Option Box → Option Box
  | some a, some b => some (hull a b)
  | some a, none => some a
  | none, b => b

def joinHigh : Option Nat → Option Nat → Option Nat
  | some a, some b => some (max a b)
  | _, _ => none

def join (a b : Cover) : Cover :=
  { first := min a.first b.first
    last := max a.last b.last
    limit := max a.limit b.limit
    low := min a.low b.low
    high := joinHigh a.high b.high
    area := joinArea a.area b.area }

def overlaps (c : Cover) (low high : Nat) : Bool :=
  decide (c.low ≤ high) && c.high.all fun h => decide (low ≤ h)

def reaches (i : Image) (c : Cover) : Bool :=
  decide (c.first ≤ i.lane) && decide (i.lane ≤ c.last) && decide (i.rank ≤ c.limit)

def admits : At → Cover → Bool
  | .box k area, c => (k.all fun k => overlaps c k k) && c.area.any (meets · area)
  | .interval low high, c => overlaps c low high
  | .key k, c => overlaps c k k
  | .keys ks, c => ks.any fun k => overlaps c k k

def mayEnter (i : Image) (c : Cover) : Bool := reaches i c && admits i.at_ c

theorem held_enters {i : Image} {r : Region} (held : holds i r = true) :
    mayEnter i (cover r) = true := by
  obtain ⟨lane, rank, at_⟩ := i
  obtain ⟨on, limit, extent⟩ := r
  simp only [holds, Bool.and_eq_true, decide_eq_true_eq] at held
  obtain ⟨⟨rfl, ranked⟩, held⟩ := held
  rcases at_ with ⟨k, _⟩ | _ | _ | _ <;> rcases extent with ⟨k', _⟩ | _ | _ | ⟨_, high⟩ <;>
    simp [inside] at held
  · obtain ⟨rfl, held⟩ := held
    cases k <;> simp [mayEnter, reaches, admits, cover, span, overlaps, ranked, held]
  · simp [mayEnter, reaches, admits, cover, span, overlaps, ranked, held]
  · cases high <;> simp_all [mayEnter, reaches, admits, cover, span, overlaps, upTo]
  · obtain ⟨k, member, low, high⟩ := held
    simp only [mayEnter, reaches, admits, cover, span, overlaps, Bool.and_eq_true,
      decide_eq_true_eq, List.any_eq_true, Option.all_some]
    exact ⟨⟨⟨decide_eq_true (Nat.le_refl _), decide_eq_true (Nat.le_refl _)⟩,
      decide_eq_true ranked⟩, k, member, decide_eq_true low, high⟩

theorem overlaps_join {a b : Cover} {low high : Nat}
    (some_ : overlaps a low high = true ∨ overlaps b low high = true) :
    overlaps (join a b) low high = true := by
  obtain ⟨_, _, _, alow, ahigh, _⟩ := a
  obtain ⟨_, _, _, blow, bhigh, _⟩ := b
  cases ahigh <;> cases bhigh <;> simp_all [overlaps, join, joinHigh] <;>
    first | exact decide_eq_true (by omega) | exact ⟨decide_eq_true (by omega), by omega⟩

theorem area_join {a b : Option Box} {area : Box}
    (some_ : a.any (meets · area) = true ∨ b.any (meets · area) = true) :
    (joinArea a b).any (meets · area) = true := by
  cases a <;> cases b <;> simp_all [joinArea, meets, hull]
  intro i
  rcases some_ with h | h <;> have := h i <;> omega

theorem enters_join {i : Image} {a b : Cover}
    (some_ : mayEnter i a = true ∨ mayEnter i b = true) : mayEnter i (join a b) = true := by
  obtain ⟨lane, rank, at_⟩ := i
  simp only [mayEnter, Bool.and_eq_true] at some_ ⊢
  constructor
  · simp only [reaches, join, Bool.and_eq_true, decide_eq_true_eq] at some_ ⊢
    exact ⟨⟨decide_eq_true (by omega), decide_eq_true (by omega)⟩, decide_eq_true (by omega)⟩
  · cases at_ with
    | box k area =>
      simp only [admits, Bool.and_eq_true] at some_ ⊢
      constructor
      · cases k with
        | none => rfl
        | some k => exact overlaps_join (some_.imp (·.2.1) (·.2.1))
      · exact area_join (some_.imp (·.2.2) (·.2.2))
    | interval | key => exact overlaps_join (some_.imp (·.2) (·.2))
    | keys ks =>
      simp only [admits, List.any_eq_true] at some_ ⊢
      rcases some_ with ⟨_, k, member, h⟩ | ⟨_, k, member, h⟩
      · exact ⟨k, member, overlaps_join (.inl h)⟩
      · exact ⟨k, member, overlaps_join (.inr h)⟩

inductive Tree where
  | leaf (region : Region)
  | node (left right : Tree)

def regions : Tree → List Region
  | .leaf r => [r]
  | .node l r => regions l ++ regions r

def summary : Tree → Cover
  | .leaf r => cover r
  | .node l r => join (summary l) (summary r)

theorem cover_never_misses {above : Tree} {i : Image} {r : Region}
    (below : r ∈ regions above) (held : holds i r = true) :
    mayEnter i (summary above) = true := by
  induction above with
  | leaf region =>
    rw [show r = region by simpa [regions] using below] at held
    exact held_enters held
  | node left right l r =>
    rcases List.mem_append.mp below with here | here
    · exact enters_join (.inl (l here))
    · exact enters_join (.inr (r here))

/-! ### One descent for both images of a changed row -/

structure Change where
  before : List Image
  after : List Image

def crosses (c : Change) (r : Region) : Bool :=
  c.before.any (holds · r) != c.after.any (holds · r)

def asked (c : Change) (above : Cover) : Bool :=
  (c.before ++ c.after).any (mayEnter · above)

def search (c : Change) : Tree → List Region
  | .leaf r => if asked c (cover r) && crosses c r then [r] else []
  | .node l r => if asked c (summary (.node l r)) then search c l ++ search c r else []

theorem search_finds_every_region (c : Change) (t : Tree) :
    search c t = (regions t).filter (crosses c) := by
  have admitted (t : Tree) (shut : asked c (summary t) = false) (r : Region)
      (below : r ∈ regions t) : crosses c r = false := by
    have none (i : Image) (member : i ∈ c.before ++ c.after) : holds i r = false := by
      cases held : holds i r with
      | false => rfl
      | true =>
        have := List.any_eq_false.mp shut i member
        exact absurd (cover_never_misses below held) this
    have old : c.before.any (holds · r) = false :=
      List.any_eq_false.mpr fun i m => by simp [none i (List.mem_append_left _ m)]
    have new : c.after.any (holds · r) = false :=
      List.any_eq_false.mpr fun i m => by simp [none i (List.mem_append_right _ m)]
    simp [crosses, old, new]
  induction t with
  | leaf r =>
    cases open_ : asked c (cover r) with
    | true => cases hit : crosses c r <;> simp [search, regions, open_, hit]
    | false => simp [search, regions, open_, admitted (.leaf r) open_ r (by simp [regions])]
  | node l r left right =>
    cases open_ : asked c (summary (.node l r)) with
    | true => simp [search, regions, open_, left, right]
    | false =>
      simp only [search, open_, Bool.false_eq_true, ite_false]
      symm
      apply List.filter_eq_nil_iff.mpr
      intro region below
      simp [admitted (.node l r) open_ region below]

/-! ### Vector -/

-- Kind (0 a box probe, 1 a stabbing probe), owner, low and high. A box
-- probe asks for the closed cube low..=high, a stabbing probe for low.
def watched : List (Nat × Nat × Nat × Nat) := [
  (0, 1, 0, 3), (0, 1, 6, 11), (0, 1, 12, 15), (0, 1, 18, 23), (0, 1, 24, 27), (0, 1, 30, 35),
  (0, 1, 36, 39), (0, 1, 42, 47), (0, 1, 48, 51), (0, 1, 54, 59), (0, 2, 0, 3), (0, 2, 6, 11),
  (0, 2, 12, 15), (0, 2, 18, 23), (0, 2, 24, 27), (0, 2, 30, 35), (0, 2, 36, 39), (0, 2, 42, 47),
  (0, 2, 48, 51), (0, 2, 54, 59), (1, 1, 2, 2), (1, 1, 8, 8), (1, 1, 14, 14), (1, 1, 20, 20),
  (1, 1, 26, 26), (1, 1, 32, 32), (1, 1, 38, 38), (1, 1, 44, 44), (1, 1, 50, 50), (1, 1, 56, 56),
  (1, 2, 2, 2), (1, 2, 8, 8), (1, 2, 14, 14), (1, 2, 20, 20), (1, 2, 26, 26), (1, 2, 32, 32),
  (1, 2, 38, 38), (1, 2, 44, 44), (1, 2, 50, 50), (1, 2, 56, 56), (0, 1, 0, 60), (0, 2, 30, 30)
]

-- One row's owner and low end. It covers the closed cube, and the closed
-- interval, from there to one above. Owner zero removes it.
def moves : List (Nat × Nat) :=
  [(1, 10), (1, 11), (1, 29), (2, 29), (2, 61), (1, 60), (0, 0), (2, 13), (2, 14)]

def crossed : List (List Nat) := [
  [1, 40],
  [2],
  [1, 2, 5],
  [5, 15, 40, 41],
  [15, 41],
  [40],
  [40],
  [12, 32],
  []
]

def cube (low high : Nat) : Box := ⟨fun _ => low, fun _ => high⟩

def regionOf (w : Nat × Nat × Nat × Nat) : Region :=
  { lane := 1000 * w.1 + w.2.1, limit := 7,
    extent := if w.1 = 0 then .box none (cube w.2.2.1 w.2.2.2) else .point w.2.2.1 }

def imagesOf (m : Nat × Nat) : List Image :=
  if m.1 = 0 then [] else
    [⟨m.1, 7, .box none (cube m.2 (m.2 + 1))⟩, ⟨1000 + m.1, 7, .interval m.2 (m.2 + 1)⟩]

/-- Regions with their numbers, in a tree of halves. -/
def halves : Nat → Region → List Region → Tree
  | 0, r, _ => .leaf r
  | _, r, [] => .leaf r
  | n + 1, r, rest@(s :: _) =>
    let cut := (rest.length + 1) / 2
    let right := rest.drop (cut - 1)
    .node (halves n r (rest.take (cut - 1))) (halves n (right.headD s) (right.drop 1))

def tree : Tree := halves 8 (regionOf (watched.headD (0, 0, 0, 0))) ((watched.drop 1).map regionOf)

def numbered (c : Change) : List Nat :=
  ((watched.map regionOf).zipIdx.filter fun (r, _) => crosses c r).map (·.2)

def observed : List (List Nat × Nat) :=
  (moves.foldl (fun (at_, out) m =>
    let c : Change := ⟨imagesOf at_, imagesOf m⟩
    (m, out ++ [(numbered c, (search c tree).length)])) ((0, 0), [])).2

theorem conforms : observed = crossed.map fun ids => (ids, ids.length) := by decide +kernel

end RegionCover
