/-
The selected routes of a copied page answered from the leaf window of the
previous descent.

Mirrors (worth-store `record_serving/access/manifest_routing/`)
  route_descent.rs                 `descend`                -> `walk`, `locateW`
  route_descent.rs                 `leaf_route_at`          -> `lookupAt`
  route_descent.rs                 `locate_along`, `RoutePath::answer_in_window`
                                                            -> `stepAlong`, `runAlong`
  reader/selected_inline_route.rs  `metadata_if_routed`     -> `runAlong`

`specs/lean/route_path_descent` shows a kept `RoutePath` answers as fresh
descents do while loading only the levels whose reference changed. The
records of one copied page still descended once each: about 70 lookups per
commit in the `--release` commit probe, each a partition point per branch
level and a binary search in the leaf. A descent now also keeps its window:
the common range of every reference it visited, the root's included. A later
record inside the window is answered from the held leaf, trying the entry
after the last one found before one binary search; any other record descends
and replaces the window. A window only answers under the root its descent
started from (`answer_in_window` compares the path's root reference).

The descent is `walk`: `pick` is the clamped `partition_point` of
`last < record` followed by the `contains` filter; on an admitted branch,
whose children are valid (`first ≤ last`) and strictly ordered
(`pair[0].last < pair[1].first`, `PhysicalRootRoutingBlock::branch`), the
predicate is partitioned, so the partition point is the `dropWhile` the model
uses. A leaf answers with the entry whose record equals the probe
(`binary_search_by` on strictly increasing records, `lookup`). Loads are the
reader's deterministic `read_shared_block` under one immutable root (`none`
is a refused load, which clears the window and propagates). The model has
explicit fuel; Rust needs none because admitted branch levels strictly
decrease.

  * `pick_eq_some_iff`: on an admitted branch the child picked for a record
    is the one child whose range holds it;
  * `windowed_eq_descent`: every record inside a descent's window descends
    to the same leaf and answers what that leaf answers, so the windowed
    answer equals a fresh descent's;
  * `lookupAt_eq_lookup`: trying the entry after the last answered one
    first never changes a leaf's answer on strictly increasing records;
  * `runAlong_eq_runFresh`: for every record sequence, answering along a
    windowed path equals descending for every record, refusals included;
    `one_descent_per_window`: records inside the first record's window
    descend once in all;
  * `vector_*`: the scenarios of `route_descent/tests/window.rs` with the
    same answers;
  * `mutant_child_window_is_caught`: a window taken from the last child
    reference alone, not intersected with the root's, routes a record the
    root does not hold.
-/

-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/record_serving/access/manifest_routing/route_descent.rs:57-214 sha256:209a0e7b7ecf2d06ee3595ce5718c6a5e840184add07cb05ce30a4ccb1ead679
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/record_serving/access/manifest_routing/reader/selected_inline_route.rs:35-70 sha256:ab936f041357f263f0c0c8e9dce3c87b45547916cc976f71961ff8bec5931172

namespace RouteLeafWindow

structure Ref where
  block : Nat
  first : Nat
  last : Nat
deriving DecidableEq, Repr

def Ref.contains (ref : Ref) (r : Nat) : Bool := decide (ref.first ≤ r) && decide (r ≤ ref.last)

inductive Block where
  | leaf (entries : List (Nat × Nat))
  | branch (children : List Ref)
deriving DecidableEq, Repr

abbrev Loader := Ref → Option Block

/-! ## One descent -/

/-- `partition_point(children, |c| c.last() < record)`, then `contains`. -/
def pick (cs : List Ref) (r : Nat) : Option Ref :=
  match cs.dropWhile (fun c => decide (c.last < r)) with
  | c :: _ => if c.contains r then some c else none
  | [] => none

/-- The leaf entry whose record equals the probe (`binary_search_by`). -/
def lookup (es : List (Nat × Nat)) (r : Nat) : Option Nat :=
  (es.find? (fun e => decide (e.1 = r))).map Prod.snd

/-- `LeafWindow` without `next`: the common range and the leaf it ends at. -/
structure Win where
  lo : Nat
  hi : Nat
  leaf : List (Nat × Nat)
deriving DecidableEq, Repr

/-- `descend` from `ref`, the window so far `lo..=hi`: `none` is a refused
load; `some (answer, window)`, the window present when the descent ended at
a leaf. -/
def walk (load : Loader) : Nat → Ref → Nat → Nat → Nat → Option (Option Nat × Option Win)
  | 0, _, _, _, _ => some (none, none)
  | n + 1, ref, r, lo, hi =>
    match load ref with
    | none => none
    | some (.leaf es) => some (lookup es r, some ⟨lo, hi, es⟩)
    | some (.branch cs) =>
      match pick cs r with
      | none => some (none, none)
      | some c => walk load n c r (max lo c.first) (min hi c.last)

def locateW (load : Loader) (fuel : Nat) (root : Ref) (r : Nat) : Option (Option Nat × Option Win) :=
  if root.contains r then walk load fuel root r root.first root.last else some (none, none)

/-- `locate_through`: the descent's answer. -/
def locate (load : Loader) (fuel : Nat) (root : Ref) (r : Nat) : Option (Option Nat) :=
  (locateW load fuel root r).map Prod.fst

/-! ## Admitted branches pick the one child holding the record -/

def SortedRefs (cs : List Ref) : Prop :=
  cs.Pairwise (fun a b => a.last < b.first) ∧ ∀ c ∈ cs, c.first ≤ c.last

def Admitted (load : Loader) : Prop :=
  ∀ ref cs, load ref = some (.branch cs) → SortedRefs cs

theorem pick_eq_some_iff :
    ∀ (cs : List Ref) (r : Nat) (c : Ref), SortedRefs cs →
      (pick cs r = some c ↔ c ∈ cs ∧ c.contains r = true)
  | [], r, c, _ => by simp [pick]
  | a :: rest, r, c, ⟨hp, hv⟩ => by
    have hrest : SortedRefs rest :=
      ⟨(List.pairwise_cons.mp hp).2, fun d hd => hv d (List.mem_cons_of_mem _ hd)⟩
    have hlt : ∀ d ∈ rest, a.last < d.first := (List.pairwise_cons.mp hp).1
    have hva : a.first ≤ a.last := hv a (List.mem_cons_self ..)
    by_cases ha : a.last < r
    · have hpick : pick (a :: rest) r = pick rest r := by
        simp [pick, List.dropWhile_cons, ha]
      rw [hpick, pick_eq_some_iff rest r c hrest]
      constructor
      · rintro ⟨hm, hc⟩; exact ⟨List.mem_cons_of_mem _ hm, hc⟩
      · rintro ⟨hm, hc⟩
        rcases List.mem_cons.mp hm with rfl | hm
        · simp [Ref.contains] at hc; omega
        · exact ⟨hm, hc⟩
    · have hpick : pick (a :: rest) r = if a.contains r then some a else none := by
        simp [pick, List.dropWhile_cons, ha]
      rw [hpick]
      by_cases hc : a.contains r = true
      · simp only [hc, ↓reduceIte, Option.some.injEq]
        constructor
        · rintro rfl; exact ⟨List.mem_cons_self .., hc⟩
        · rintro ⟨hm, hcc⟩
          rcases List.mem_cons.mp hm with rfl | hm
          · rfl
          · have := hlt c hm
            simp [Ref.contains] at hcc hc
            omega
      · simp only [hc, Bool.false_eq_true, ↓reduceIte, reduceCtorEq, false_iff, not_and]
        intro hm hcc
        rcases List.mem_cons.mp hm with rfl | hm
        · exact hc hcc
        · have := hlt c hm
          simp [Ref.contains] at hcc hc
          omega

/-! ## The window: every record in it descends to the same leaf -/

theorem walk_window_bounds (load : Loader) :
    ∀ (n : Nat) (ref : Ref) (r lo hi : Nat) (a : Option Nat) (w : Win),
      walk load n ref r lo hi = some (a, some w) → lo ≤ w.lo ∧ w.hi ≤ hi
  | 0, _, _, _, _, _, _, h => by simp [walk] at h
  | n + 1, ref, r, lo, hi, a, w, h => by
    simp only [walk] at h
    split at h
    · simp at h
    · simp only [Option.some.injEq, Prod.mk.injEq] at h
      obtain ⟨_, rfl⟩ := h
      exact ⟨Nat.le_refl _, Nat.le_refl _⟩
    · split at h
      · simp at h
      · rename_i c _
        have := walk_window_bounds load n c r _ _ a w h
        omega

theorem walk_window (load : Loader) (hadm : Admitted load) :
    ∀ (n : Nat) (ref : Ref) (r r' lo hi : Nat) (a : Option Nat) (w : Win),
      walk load n ref r lo hi = some (a, some w) → w.lo ≤ r' → r' ≤ w.hi →
        walk load n ref r' lo hi = some (lookup w.leaf r', some w)
  | 0, _, _, _, _, _, _, _, h, _, _ => by simp [walk] at h
  | n + 1, ref, r, r', lo, hi, a, w, h, hlo, hhi => by
    simp only [walk] at h ⊢
    split at h
    · simp at h
    · rename_i es hl
      simp only [Option.some.injEq, Prod.mk.injEq] at h
      obtain ⟨_, rfl⟩ := h
      simp [hl]
    · rename_i cs hl
      split at h
      · simp at h
      · rename_i c hp
        have hb := walk_window_bounds load n c r _ _ a w h
        have hs := hadm ref cs hl
        have hc : c ∈ cs ∧ c.contains r = true := (pick_eq_some_iff cs r c hs).mp hp
        have hc' : c.contains r' = true := by
          simp only [Ref.contains, Bool.and_eq_true, decide_eq_true_eq]; omega
        have hp' : pick cs r' = some c := (pick_eq_some_iff cs r' c hs).mpr ⟨hc.1, hc'⟩
        simp only [hl, hp']
        exact walk_window load hadm n c r r' _ _ a w h hlo hhi

/-- A record inside the window of a descent from `root` descends to that
window's leaf, so the leaf's answer is the descent's. -/
theorem windowed_eq_descent (load : Loader) (hadm : Admitted load) (fuel : Nat) (root : Ref)
    (r r' : Nat) (a : Option Nat) (w : Win) (h : locateW load fuel root r = some (a, some w))
    (hlo : w.lo ≤ r') (hhi : r' ≤ w.hi) :
    locateW load fuel root r' = some (lookup w.leaf r', some w) := by
  unfold locateW at h ⊢
  split at h
  · have hb := walk_window_bounds load fuel root r _ _ a w h
    have hc : root.contains r' = true := by
      simp only [Ref.contains, Bool.and_eq_true, decide_eq_true_eq]; omega
    simp only [hc, ↓reduceIte]
    exact walk_window load hadm fuel root r r' _ _ a w h hlo hhi
  · simp at h

/-! ## The entry after the last one answered -/

/-- `leaf_route_at`: the entry at `next` when it holds the record, else the
search; and the entry after the answer for the next record. -/
def lookupAt (es : List (Nat × Nat)) (r next : Nat) : Option Nat × Nat :=
  match es[next]? with
  | some e => if e.1 = r then (some e.2, next + 1) else search
  | none => search
where
  search : Option Nat × Nat :=
    let below := (es.takeWhile (fun e => decide (e.1 < r))).length
    match lookup es r with
    | some v => (some v, below + 1)
    | none => (none, below)

theorem find_of_mem_sorted :
    ∀ (es : List (Nat × Nat)) (e : Nat × Nat), es.Pairwise (fun a b => a.1 < b.1) → e ∈ es →
      es.find? (fun x => decide (x.1 = e.1)) = some e
  | [], _, _, h => by simp at h
  | a :: rest, e, hs, hm => by
    rcases List.mem_cons.mp hm with rfl | hm
    · simp
    · have hlt := (List.pairwise_cons.mp hs).1 e hm
      have hne : a.1 ≠ e.1 := Nat.ne_of_lt hlt
      simp only [List.find?_cons, hne, decide_false]
      exact find_of_mem_sorted rest e (List.pairwise_cons.mp hs).2 hm

theorem lookupAt_eq_lookup (es : List (Nat × Nat)) (r next : Nat)
    (hs : es.Pairwise (fun a b => a.1 < b.1)) : (lookupAt es r next).1 = lookup es r := by
  unfold lookupAt
  split
  · rename_i e he
    split
    · rename_i her
      have hm : e ∈ es := List.mem_of_getElem? he
      have hf := find_of_mem_sorted es e hs hm
      simp only [lookup, ← her, hf, Option.map_some]
    · simp only [lookupAt.search]; split <;> simp_all
  · simp only [lookupAt.search]; split <;> simp_all

/-! ## A page's records along a windowed path -/

/-- The window of the path's last descent and its `next` entry. -/
abbrev Held := Option (Win × Nat)

/-- `locate_along`: a record inside the held window is answered from its
leaf; any other descends (counted) and replaces the window. -/
def stepAlong (load : Loader) (fuel : Nat) (root : Ref) (held : Held) (r : Nat) :
    Option (Option Nat × Held × Nat) :=
  match held with
  | some (w, next) =>
    if w.lo ≤ r ∧ r ≤ w.hi then
      let (a, next') := lookupAt w.leaf r next
      some (a, some (w, next'), 0)
    else descendStep
  | none => descendStep
where
  descendStep : Option (Option Nat × Held × Nat) :=
    (locateW load fuel root r).map fun (a, w) => (a, w.map (·, 0), 1)

/-- Answers and descents along a path, stopping at a refused load. -/
def runAlong (load : Loader) (fuel : Nat) (root : Ref) :
    Held → List Nat → Option (List (Option Nat) × Nat)
  | _, [] => some ([], 0)
  | held, r :: rs =>
    match stepAlong load fuel root held r with
    | none => none
    | some (a, held', c) =>
      (runAlong load fuel root held' rs).map fun (as, cs) => (a :: as, c + cs)

/-- One descent per record. -/
def runFresh (load : Loader) (fuel : Nat) (root : Ref) : List Nat → Option (List (Option Nat))
  | [] => some []
  | r :: rs =>
    match locate load fuel root r with
    | none => none
    | some a => (runFresh load fuel root rs).map (a :: ·)

/-- Every leaf the loader returns holds strictly increasing records. -/
def LeavesSorted (load : Loader) : Prop :=
  ∀ ref es, load ref = some (.leaf es) → es.Pairwise (fun a b => a.1 < b.1)

theorem walk_leaf (load : Loader) :
    ∀ (n : Nat) (ref : Ref) (r lo hi : Nat) (a : Option Nat) (w : Win),
      walk load n ref r lo hi = some (a, some w) → ∃ ref', load ref' = some (.leaf w.leaf)
  | 0, _, _, _, _, _, _, h => by simp [walk] at h
  | n + 1, ref, r, lo, hi, a, w, h => by
    simp only [walk] at h
    split at h
    · simp at h
    · rename_i es hl
      simp only [Option.some.injEq, Prod.mk.injEq] at h
      obtain ⟨_, rfl⟩ := h
      exact ⟨ref, hl⟩
    · split at h
      · simp at h
      · exact walk_leaf load n _ r _ _ a w h

/-- A held window is one a descent from `root` produced. -/
def HeldValid (load : Loader) (fuel : Nat) (root : Ref) : Held → Prop
  | none => True
  | some (w, _) => ∃ r a, locateW load fuel root r = some (a, some w)

theorem step_eq_locate (load : Loader) (hadm : Admitted load) (hleaf : LeavesSorted load)
    (fuel : Nat) (root : Ref) (held : Held) (hv : HeldValid load fuel root held) (r : Nat) :
    (stepAlong load fuel root held r).map (·.1) = locate load fuel root r ∧
      ∀ a held' c, stepAlong load fuel root held r = some (a, held', c) →
        HeldValid load fuel root held' := by
  have hdesc : (stepAlong.descendStep load fuel root r).map (·.1) = locate load fuel root r ∧
      ∀ a held' c, stepAlong.descendStep load fuel root r = some (a, held', c) →
        HeldValid load fuel root held' := by
    unfold stepAlong.descendStep locate
    refine ⟨by cases locateW load fuel root r <;> simp, ?_⟩
    intro a held' c h
    cases hl : locateW load fuel root r with
    | none => simp [hl] at h
    | some p =>
      obtain ⟨a₀, w₀⟩ := p
      simp only [hl, Option.map_some, Option.some.injEq, Prod.mk.injEq] at h
      obtain ⟨_, rfl, _⟩ := h
      cases w₀ with
      | none => trivial
      | some w => exact ⟨r, a₀, hl⟩
  unfold stepAlong
  split
  · rename_i w next
    split
    · rename_i hin
      obtain ⟨r₀, a₀, hw⟩ := hv
      have he := windowed_eq_descent load hadm fuel root r₀ r a₀ w hw hin.1 hin.2
      obtain ⟨ref', hl'⟩ : ∃ ref', load ref' = some (.leaf w.leaf) := by
        unfold locateW at hw
        split at hw
        · exact walk_leaf load fuel root r₀ _ _ a₀ w hw
        · simp at hw
      have hs := hleaf ref' w.leaf hl'
      refine ⟨?_, ?_⟩
      · simp only [Option.map_some, locate, he, lookupAt_eq_lookup _ _ _ hs]
      · intro a held' c h
        simp only [Option.some.injEq, Prod.mk.injEq] at h
        obtain ⟨_, rfl, _⟩ := h
        exact ⟨r₀, a₀, hw⟩
    · exact hdesc
  · exact hdesc

/-- Answering a page's records along a windowed path equals descending for
each record, refusals included, from any window a descent produced. -/
theorem runAlong_eq_runFresh (load : Loader) (hadm : Admitted load) (hleaf : LeavesSorted load)
    (fuel : Nat) (root : Ref) :
    ∀ (rs : List Nat) (held : Held), HeldValid load fuel root held →
      (runAlong load fuel root held rs).map (·.1) = runFresh load fuel root rs
  | [], _, _ => rfl
  | r :: rs, held, hv => by
    obtain ⟨heq, hnext⟩ := step_eq_locate load hadm hleaf fuel root held hv r
    simp only [runAlong, runFresh]
    cases hs : stepAlong load fuel root held r with
    | none =>
      rw [hs] at heq
      simp only [Option.map_none] at heq
      simp [← heq]
    | some s =>
      obtain ⟨a, held', c⟩ := s
      rw [hs] at heq
      simp only [Option.map_some] at heq
      simp only [← heq]
      have ih := runAlong_eq_runFresh load hadm hleaf fuel root rs held' (hnext a held' c hs)
      cases hr : runAlong load fuel root held' rs with
      | none => rw [hr] at ih; simp [← ih]
      | some p => rw [hr] at ih; simp [← ih]

/-- Records inside the window the first record's descent produced descend
once in all. -/
theorem one_descent_per_window (load : Loader) (fuel : Nat) (root : Ref) (r : Nat)
    (a : Option Nat) (w : Win) (h : locateW load fuel root r = some (a, some w)) :
    ∀ (rs : List Nat) (next : Nat), (∀ r' ∈ rs, w.lo ≤ r' ∧ r' ≤ w.hi) →
      ∃ answers, runAlong load fuel root (some (w, next)) rs = some (answers, 0)
  | [], _, _ => ⟨[], rfl⟩
  | r' :: rs, next, hin => by
    have h' := hin r' (List.mem_cons_self ..)
    obtain ⟨answers, ih⟩ := one_descent_per_window load fuel root r a w h rs
      (lookupAt w.leaf r' next).2 (fun x hx => hin x (List.mem_cons_of_mem _ hx))
    refine ⟨(lookupAt w.leaf r' next).1 :: answers, ?_⟩
    simp only [runAlong, stepAlong, h', and_self, ↓reduceIte, ih, Option.map_some]

/-! ## Concrete vectors (`route_descent/tests/window.rs`) -/

def leafRef (block first last : Nat) : Ref := ⟨block, first, last⟩
def entries (rs : List Nat) : List (Nat × Nat) := rs.map fun r => (r, r)

/-- `Tree::new(&[&[2, 3], &[6, 8, 9]], Some((2, 7)))`: a leaf wider than its
root reference. -/
def wideRoot : Ref := ⟨1, 2, 7⟩
def wideLoad : Loader := fun ref =>
  match ref.block with
  | 1 => some (.branch [leafRef 2 2 3, leafRef 3 6 9])
  | 2 => some (.leaf (entries [2, 3]))
  | 3 => some (.leaf (entries [6, 8, 9]))
  | _ => none

/-- `a_leaf_wider_than_its_root_reference_answers_only_inside_the_root_range`:
record 6 opens the window `6..=7`, and 8 and 9 descend and are refused by
the root, as along the Rust path. -/
theorem vector_wide_leaf :
    locateW wideLoad 4 wideRoot 6 = some (some 6, some ⟨6, 7, entries [6, 8, 9]⟩) ∧
      runAlong wideLoad 4 wideRoot none [6, 8, 9] = some ([some 6, none, none], 3) ∧
      runFresh wideLoad 4 wideRoot [6, 8, 9] = some [some 6, none, none] := by
  decide

/-- `the_window_intersects_every_reference_of_a_deep_descent`: the mid
reference `2..=4` is narrower than its leaf `1..=6`. -/
def deepRoot : Ref := ⟨1, 1, 11⟩
def deepLoad : Loader := fun ref =>
  match ref.block with
  | 1 => some (.branch [leafRef 2 2 4, leafRef 3 10 11])
  | 2 => some (.branch [leafRef 4 1 6])
  | 3 => some (.branch [leafRef 5 10 11])
  | 4 => some (.leaf (entries [1, 2, 3, 4, 5, 6]))
  | 5 => some (.leaf (entries [10, 11]))
  | _ => none

theorem vector_deep_window :
    locateW deepLoad 4 deepRoot 3 = some (some 3, some ⟨2, 4, entries [1, 2, 3, 4, 5, 6]⟩) ∧
      runAlong deepLoad 4 deepRoot none [3, 5, 4, 2, 10] =
        some ([some 3, none, some 4, some 2, some 10], 4) ∧
      runFresh deepLoad 4 deepRoot [3, 5, 4, 2, 10] = some [some 3, none, some 4, some 2, some 10] := by
  decide

/-- `records_inside_the_window_descend_once_and_count_only_the_leaf_search`. -/
def shareRoot : Ref := ⟨1, 1, 8⟩
def shareLoad : Loader := fun ref =>
  match ref.block with
  | 1 => some (.branch [leafRef 2 1 5, leafRef 3 7 8])
  | 2 => some (.leaf (entries [1, 2, 3, 4, 5]))
  | 3 => some (.leaf (entries [7, 8]))
  | _ => none

theorem vector_shared_leaf_descends_once :
    runAlong shareLoad 4 shareRoot none [1, 2, 3, 4, 5] =
      some ([some 1, some 2, some 3, some 4, some 5], 1) := by
  decide

/-- `a_record_between_children_leaves_no_window`. -/
theorem vector_between_children_leaves_no_window :
    locateW shareLoad 4 shareRoot 6 = some (none, none) ∧
      runAlong shareLoad 4 shareRoot none [2, 6, 8] = some ([some 2, none, some 8], 3) := by
  decide

/-! ## Mutant: a window from the last child reference alone -/

def walkChildWindow (load : Loader) : Nat → Ref → Nat → Nat → Nat → Option (Option Nat × Option Win)
  | 0, _, _, _, _ => some (none, none)
  | n + 1, ref, r, lo, hi =>
    match load ref with
    | none => none
    | some (.leaf es) => some (lookup es r, some ⟨lo, hi, es⟩)
    | some (.branch cs) =>
      match pick cs r with
      | none => some (none, none)
      | some c => walkChildWindow load n c r c.first c.last

/-- Concrete mutant kill: the child-only window `6..=9` answers 8 from the
wide leaf, which the root `2..=7` does not hold. -/
theorem mutant_child_window_is_caught :
    walkChildWindow wideLoad 4 wideRoot 6 wideRoot.first wideRoot.last =
        some (some 6, some ⟨6, 9, entries [6, 8, 9]⟩) ∧
      lookup (entries [6, 8, 9]) 8 = some 8 ∧ locate wideLoad 4 wideRoot 8 = some none := by
  decide

end RouteLeafWindow
