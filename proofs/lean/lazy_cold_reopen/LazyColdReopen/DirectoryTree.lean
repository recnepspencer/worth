import LazyColdReopen.TimeM
import LazyColdReopen.Model
import LazyColdReopen.Equivalence

/-!
# Multi-Way `DirectoryTree` (`DirectoryPage::Branch`) Connected to `lazyRead` (Issue #692)

Models `crates/worth-relational-storage/src/storage/residency/chunked/paged_directory/`:
  - `DirectoryPage::Leaf(Vec<(K, V)>)` -> `DirectoryTree.leaf (entries : List ColdPage)`
  - `DirectoryPage::Branch(Vec<DirectoryChild<K>>)` -> `DirectoryTree.branch (children : ChildList)`
    where each child carries its inclusive `[first, last]` key range and subtree,
    matching `DirectoryChild { first, last, page }`.
  - `MAX_DIRECTORY_DEPTH = 64` (matching `cursor.rs:16`).

Proves:
  1. `faultRead_steps_le_height`: demand-faulting along the unique root-to-leaf
     path faults `≤ 1` cold page per tree level (`≤ t.height`).
  2. `uniformDepth_fanout2_height_le_log2`: any uniform-depth multi-way tree
     with internal fan-out `≥ 2` satisfies `t.height ≤ Nat.log2 t.leafCount + 1`.
  3. `faultRead_matches_coldReadResult`: on any canonical multi-way tree
     (sorted disjoint child ranges `[first, last]`), `faultRead t k` returns the
     exact same `ReadResult` as `coldReadResult t.allPages k`.
  4. `lazyRead_matches_directoryTree`: directly connects `DirectoryTree.faultRead`
     to `LazyRuntime.lazyRead` when `rt.disk.currentColdPages = t.allPages`.
  5. `firstPointRead_steps_le_height`, `firstPointRead_hot_hit_zero_cold_faults`,
     and `firstPointRead_log_bound`: end-to-end `O(log N)` first point read bound.
-/
namespace LazyColdReopen

/-- Maximum B-tree depth enforced by `DirectoryCursor` (`cursor.rs:16`). -/
def MAX_DIRECTORY_DEPTH : Nat := 64

mutual
  /-- Multi-way paged directory tree matching `DirectoryPage::Leaf` / `DirectoryPage::Branch`. -/
  inductive DirectoryTree where
    | leaf (entries : List ColdPage)
    | branch (children : ChildList)
    deriving DecidableEq, Repr

  /-- Ordered list of `(first, last, child)` entries inside a `DirectoryPage::Branch`. -/
  inductive ChildList where
    | nil
    | cons (first last : Nat) (child : DirectoryTree) (rest : ChildList)
    deriving DecidableEq, Repr
end

namespace DirectoryTree

mutual
  def height : DirectoryTree → Nat
    | .leaf _ => 1
    | .branch cs => childMaxHeight cs + 1

  def childMaxHeight : ChildList → Nat
    | .nil => 0
    | .cons _ _ c rest => max c.height (childMaxHeight rest)
end

mutual
  def leafCount : DirectoryTree → Nat
    | .leaf _ => 1
    | .branch cs => childLeafCount cs

  def childLeafCount : ChildList → Nat
    | .nil => 0
    | .cons _ _ c rest => c.leafCount + childLeafCount rest
end

def childLen : ChildList → Nat
  | .nil => 0
  | .cons _ _ _ rest => 1 + childLen rest

mutual
  /-- Flatten all leaf `ColdPage`s in ascending order (maps tree to `DiskHome.currentColdPages`). -/
  def allPages : DirectoryTree → List ColdPage
    | .leaf entries => entries
    | .branch cs => childAllPages cs

  def childAllPages : ChildList → List ColdPage
    | .nil => []
    | .cons _ _ c rest => c.allPages ++ childAllPages rest
end

mutual
  /-- Uniform leaf depth + internal fan-out `≥ 2` (standard B-tree invariant). -/
  def UniformFanout2 : DirectoryTree → Prop
    | .leaf _ => True
    | .branch cs =>
      2 ≤ childLen cs ∧
      ∃ h, childAllHeight cs h ∧ childUniformFanout2 cs

  def childAllHeight : ChildList → Nat → Prop
    | .nil, _ => True
    | .cons _ _ c rest, h => c.height = h ∧ childAllHeight rest h

  def childUniformFanout2 : ChildList → Prop
    | .nil => True
    | .cons _ _ c rest => c.UniformFanout2 ∧ childUniformFanout2 rest
end

mutual
  /-- Canonical ascending disjoint `[first, last]` child ranges (`page.rs:39-50`). -/
  def Canonical : DirectoryTree → Prop
    | .leaf _ => True
    | .branch cs => childCanonical cs

  def childCanonical : ChildList → Prop
    | .nil => True
    | .cons first last c rest =>
      first ≤ last ∧
      (∀ p ∈ c.allPages, first ≤ p.pageId ∧ p.pageId ≤ last) ∧
      (∀ p ∈ childAllPages rest, last < p.pageId) ∧
      c.Canonical ∧
      childCanonical rest
end

mutual
  /-- Demand-faulted point read: faults 1 cold page per tree level (`TimeM.tick`
      on each visited leaf/branch page; intra-page child scan incurs 0 extra faults). -/
  def faultRead : DirectoryTree → Nat → TimeM ReadResult
    | .leaf entries, k => TimeM.tick (coldReadResult entries k)
    | .branch cs, k =>
      TimeM.bind (TimeM.tick ()) fun _ => faultReadChildren cs k

  def faultReadChildren : ChildList → Nat → TimeM ReadResult
    | .nil, _ => TimeM.pure .missing
    | .cons first last c rest, k =>
      if k ≤ last then
        if first ≤ k then faultRead c k else TimeM.pure .missing
      else
        faultReadChildren rest k
end

/-- First point read after lazy reopen: 1 step to probe `hotOverlay` (tombstone
    returns `.missing` with 0 cold faults), else descend `DirectoryTree`. -/
def firstPointReadTimed (hotOverlay : List (Nat × Option Nat)) (t : DirectoryTree) (k : Nat) :
    TimeM ReadResult :=
  TimeM.bind (TimeM.tick (lookupAssoc hotOverlay k)) fun
    | some (some v) => TimeM.pure (.found v)
    | some none => TimeM.pure .missing
    | none => faultRead t k

/-! ## Step-bound proofs -/

mutual
  theorem faultRead_steps_le_height :
      ∀ (t : DirectoryTree) (k : Nat), (faultRead t k).steps ≤ t.height
    | .leaf _, _ => Nat.le_refl 1
    | .branch cs, k => by
      have h := faultReadChildren_steps_le_height cs k
      simp only [faultRead, height, TimeM.bind_steps, TimeM.tick_steps]
      omega

  theorem faultReadChildren_steps_le_height :
      ∀ (cs : ChildList) (k : Nat), (faultReadChildren cs k).steps ≤ childMaxHeight cs
    | .nil, _ => Nat.le_refl 0
    | .cons first last c rest, k => by
      simp only [faultReadChildren, childMaxHeight]
      by_cases hle : k ≤ last
      · simp only [hle, ite_true]
        by_cases hge : first ≤ k
        · simp only [hge, ite_true]
          have hc := faultRead_steps_le_height c k
          omega
        · simp only [hge, ite_false, TimeM.pure_steps]; omega
      · simp only [hle, ite_false]
        have hr := faultReadChildren_steps_le_height rest k
        omega
end

/-- Bounded depth corollary matching `MAX_DIRECTORY_DEPTH` (`cursor.rs:16`). -/
theorem faultRead_steps_le_maxDepth (t : DirectoryTree) (k : Nat)
    (hdepth : t.height ≤ MAX_DIRECTORY_DEPTH) :
    (faultRead t k).steps ≤ MAX_DIRECTORY_DEPTH :=
  Nat.le_trans (faultRead_steps_le_height t k) hdepth

theorem firstPointRead_steps_le_height (hotOverlay : List (Nat × Option Nat))
    (t : DirectoryTree) (k : Nat) :
    (firstPointReadTimed hotOverlay t k).steps ≤ 1 + t.height := by
  simp only [firstPointReadTimed, TimeM.bind_steps, TimeM.tick_steps, TimeM.tick_val]
  cases hhot : lookupAssoc hotOverlay k with
  | some optV => cases optV <;> simp only [TimeM.pure_steps] <;> omega
  | none =>
    dsimp only
    have h := faultRead_steps_le_height t k
    omega

theorem firstPointRead_hot_hit_zero_cold_faults (hotOverlay : List (Nat × Option Nat))
    (t : DirectoryTree) (k : Nat) (optV : Option Nat)
    (hhit : lookupAssoc hotOverlay k = some optV) :
    (firstPointReadTimed hotOverlay t k).steps = 1 := by
  cases optV <;> simp [firstPointReadTimed, hhit]

/-! ## Logarithmic height bound for uniform-depth multi-way trees (fan-out ≥ 2) -/

theorem height_pos : ∀ (t : DirectoryTree), 1 ≤ t.height
  | .leaf _ => Nat.le_refl 1
  | .branch _ => by simp only [height]; omega

theorem childMaxHeight_eq_of_allHeight :
    ∀ (cs : ChildList) (h : Nat), 1 ≤ childLen cs → childAllHeight cs h → childMaxHeight cs = h
  | .nil, _, hlen, _ => by simp [childLen] at hlen
  | .cons _ _ c .nil, h, _, ⟨hc, _⟩ => by simp [childMaxHeight, hc]
  | .cons _ _ c (.cons f2 l2 c2 rest), h, _, ⟨hc, hall⟩ => by
    have ih := childMaxHeight_eq_of_allHeight (.cons f2 l2 c2 rest) h (by simp [childLen]) hall
    change max c.height (childMaxHeight (.cons f2 l2 c2 rest)) = h
    rw [hc, ih, Nat.max_self]

mutual
  theorem uniformFanout2_pow_le_leafCount :
      ∀ (t : DirectoryTree), t.UniformFanout2 → 2 ^ (t.height - 1) ≤ t.leafCount
    | .leaf _, _ => Nat.le_refl 1
    | .branch cs, ⟨hfan, h, hall, huni⟩ => by
      have hmax : childMaxHeight cs = h :=
        childMaxHeight_eq_of_allHeight cs h (by omega) hall
      have hsum := childUniformFanout2_pow_le cs h hall huni
      have hpos : 1 ≤ h := by
        cases cs with
        | nil => simp [childLen] at hfan
        | cons _ _ c _ => rw [← hall.1]; exact height_pos c
      simp only [height, leafCount, hmax, Nat.add_sub_cancel]
      cases hh : h with
      | zero => omega
      | succ m =>
        rw [hh] at hsum
        simp only [Nat.add_sub_cancel] at hsum
        have hmul : 2 * 2 ^ m ≤ childLen cs * 2 ^ m := Nat.mul_le_mul_right _ hfan
        have hpow : 2 ^ (m + 1) = 2 * 2 ^ m := by rw [Nat.pow_succ, Nat.mul_comm]
        omega

  theorem childUniformFanout2_pow_le :
      ∀ (cs : ChildList) (h : Nat),
        childAllHeight cs h → childUniformFanout2 cs →
        childLen cs * 2 ^ (h - 1) ≤ childLeafCount cs
    | .nil, _, _, _ => by simp [childLen, childLeafCount]
    | .cons _ _ c rest, h, ⟨hc, hall⟩, ⟨huc, hurest⟩ => by
      have h1 := uniformFanout2_pow_le_leafCount c huc
      rw [hc] at h1
      have h2 := childUniformFanout2_pow_le rest h hall hurest
      simp only [childLen, childLeafCount, Nat.add_mul, Nat.one_mul]
      omega
end

/-- Theorem: Any uniform-depth multi-way `DirectoryTree` with fan-out `≥ 2`
    satisfies `t.height ≤ Nat.log2 t.leafCount + 1`. -/
theorem uniformDepth_fanout2_height_le_log2 (t : DirectoryTree) (hu : t.UniformFanout2) :
    t.height ≤ Nat.log2 t.leafCount + 1 := by
  have hpow := uniformFanout2_pow_le_leafCount t hu
  have hpos := height_pos t
  have hleafPos : t.leafCount ≠ 0 := by
    have : 0 < 2 ^ (t.height - 1) := Nat.two_pow_pos _
    omega
  have hle : t.height - 1 ≤ Nat.log2 t.leafCount := (Nat.le_log2 hleafPos).mpr hpow
  omega

/-- Theorem: End-to-end `O(log N)` bound on `firstPointReadTimed` for multi-way trees. -/
theorem firstPointRead_log_bound (hotOverlay : List (Nat × Option Nat))
    (t : DirectoryTree) (k : Nat) (hu : t.UniformFanout2) :
    (firstPointReadTimed hotOverlay t k).steps ≤ Nat.log2 t.leafCount + 2 := by
  have h1 := firstPointRead_steps_le_height hotOverlay t k
  have h2 := uniformDepth_fanout2_height_le_log2 t hu
  omega

/-! ## Semantic equivalence connecting `DirectoryTree` to `DiskHome.coldPages` and `lazyRead` -/

theorem lookupCold_append_none_left :
    ∀ (xs ys : List ColdPage) (k : Nat),
      (∀ p ∈ xs, p.pageId ≠ k) →
      lookupCold (xs ++ ys) k = lookupCold ys k
  | [], _, _, _ => rfl
  | p :: rest, ys, k, hne => by
    have hp : p.pageId ≠ k := hne p (List.Mem.head _)
    simp only [List.cons_append, lookupCold, hp, ite_false]
    exact lookupCold_append_none_left rest ys k (fun q hm => hne q (List.Mem.tail _ hm))

theorem lookupCold_append_none_right :
    ∀ (xs ys : List ColdPage) (k : Nat),
      (∀ p ∈ ys, p.pageId ≠ k) →
      lookupCold (xs ++ ys) k = lookupCold xs k
  | [], ys, k, hne => by
    induction ys with
    | nil => rfl
    | cons p rest ih =>
      have hp : p.pageId ≠ k := hne p (List.Mem.head _)
      simp only [List.nil_append, lookupCold, hp, ite_false]
      exact ih (fun q hm => hne q (List.Mem.tail _ hm))
  | p :: rest, ys, k, hne => by
    simp only [List.cons_append, lookupCold]
    by_cases hp : p.pageId = k
    · simp [hp]
    · simp only [hp, ite_false]
      exact lookupCold_append_none_right rest ys k hne

theorem lookupCold_none_of_all_ne :
    ∀ (xs : List ColdPage) (k : Nat), (∀ p ∈ xs, p.pageId ≠ k) → lookupCold xs k = none
  | [], _, _ => rfl
  | p :: rest, k, hne => by
    have hp : p.pageId ≠ k := hne p (List.Mem.head _)
    simp only [lookupCold, hp, ite_false]
    exact lookupCold_none_of_all_ne rest k (fun q hm => hne q (List.Mem.tail _ hm))

mutual
  /-- Semantic equivalence: multi-way `DirectoryTree.faultRead` agrees identically
      with `coldReadResult t.allPages k` on every canonical tree. -/
  theorem faultRead_matches_coldReadResult :
      ∀ (t : DirectoryTree) (k : Nat), t.Canonical →
        (faultRead t k).val = coldReadResult t.allPages k
    | .leaf _, _, _ => rfl
    | .branch cs, k, hcan => by
      simp only [faultRead, allPages, TimeM.bind_val]
      exact faultReadChildren_matches_coldReadResult cs k hcan

  theorem faultReadChildren_matches_coldReadResult :
      ∀ (cs : ChildList) (k : Nat), childCanonical cs →
        (faultReadChildren cs k).val = coldReadResult (childAllPages cs) k
    | .nil, _, _ => rfl
    | .cons first last c rest, k, ⟨hfl, hbounds, hrestGt, hcanC, hcanRest⟩ => by
      simp only [faultReadChildren, childAllPages]
      by_cases hle : k ≤ last
      · simp only [hle, ite_true]
        by_cases hge : first ≤ k
        · simp only [hge, ite_true]
          rw [faultRead_matches_coldReadResult c k hcanC]
          simp only [coldReadResult]
          rw [lookupCold_append_none_right c.allPages (childAllPages rest) k
            (fun p hm => by have := hrestGt p hm; omega)]
        · simp only [hge, ite_false, TimeM.pure_val]
          have hnone1 : ∀ p ∈ c.allPages, p.pageId ≠ k := fun p hm => by
            have := hbounds p hm; omega
          have hnone2 : ∀ p ∈ childAllPages rest, p.pageId ≠ k := fun p hm => by
            have := hrestGt p hm; omega
          have hall : ∀ p ∈ c.allPages ++ childAllPages rest, p.pageId ≠ k := by
            intro p hm
            rcases List.mem_append.mp hm with h1 | h2
            · exact hnone1 p h1
            · exact hnone2 p h2
          simp [coldReadResult, lookupCold_none_of_all_ne _ k hall]
      · simp only [hle, ite_false]
        rw [faultReadChildren_matches_coldReadResult rest k hcanRest]
        simp only [coldReadResult]
        rw [lookupCold_append_none_left c.allPages (childAllPages rest) k
          (fun p hm => by have := hbounds p hm; omega)]
end

/-- Direct bridge to `LazyRuntime.lazyRead`: when `rt.disk.currentColdPages = t.allPages`
    for a canonical multi-way `DirectoryTree`, `lazyRead` and `firstPointReadTimed`
    agree identically modulo `.budgetRefused`. -/
theorem lazyRead_matches_directoryTree {rt : LazyRuntime} (hwf : WellFormed rt)
    (t : DirectoryTree) (hcan : t.Canonical)
    (hpages : rt.disk.currentColdPages = t.allPages) (k : Nat) :
    (lazyRead rt k).2 = .budgetRefused ∨
    (lazyRead rt k).2 = (firstPointReadTimed rt.hotOverlay t k).val := by
  have hlog := lazyRead_matches_logical_modulo_refusal hwf k
  rw [hpages] at hlog
  simp only [firstPointReadTimed, TimeM.bind_val, TimeM.tick_val]
  cases hhot : lookupAssoc rt.hotOverlay k with
  | some optV =>
    rw [hhot] at hlog
    cases optV <;> exact hlog
  | none =>
    rw [hhot] at hlog
    rw [faultRead_matches_coldReadResult t k hcan]
    exact hlog

end DirectoryTree

end LazyColdReopen
