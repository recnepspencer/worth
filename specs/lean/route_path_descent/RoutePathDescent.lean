/-
Resolving the selected routes of a copied page through one kept route path.

Mirrors (worth-store `record_serving/access/manifest_routing/`)
  route_descent.rs                 `locate_through`        -> `descend`, `locate`
  route_descent.rs                 `RoutePath::block`      -> `blockAt`
  reader.rs                        `LoadedRouteBlock`      -> `fresh`
  reader/selected_inline_route.rs  `SelectedInlineRoutes`  -> `locateKept`, `runKept`
                                   (through `locate_along`, which first answers
                                   from the leaf window of the previous descent:
                                   `specs/lean/route_leaf_window`)
  (master `1d2ed026e7`)            `selected_inline_metadata_if_routed`
                                   (one `locate` per record) -> `runFresh`

A WAL-first commit appending to the published tail page copies the page
forward, so every record already on that page gets a new placement and its
current selected route must be read first. On master each record descended
the routing tree from the root through `ManifestReader::locate`, loading,
integrity-admitting and decoding every block on the path again: about 14
records and 28 block loads per commit in the `--release` parity probe, all in
a two-level tree whose records mostly share one leaf. Now the records of a
page descend through a kept `RoutePath`: the decoded block of each level of
the previous descent. A level whose block reference is the one the descent
needs again is read from the path; any other level is loaded and replaces the
path from that level down.

The descent itself is unchanged, and is parameterised here by the leaf
lookup and the child choice it uses (binary search and partition point in
Rust), so the results hold for every choice. Blocks are named by references;
the loader is the reader's deterministic `read_block` under one immutable
root (`none` is a refused load). The model has explicit fuel; Rust needs none
because admitted branch levels strictly decrease, and both readers use the
same descent.

  * `kept_eq_fresh`, `runKept_eq_runFresh`: for every tree, child choice and
    record sequence, descending through a kept path answers exactly as fresh
    descents do, refusals included, and the kept path stays coherent with the
    loader (it only holds blocks the loader returns for their references);
  * `fresh_loads_every_level`: a fresh descent loads one block per level it
    visits; `kept_loads_le_fresh`: a kept path never loads more;
    `shared_path_loads_nothing`: a record whose descent visits the same
    references as the previous one loads nothing;
  * `vector_*`: the scenarios of `route_descent/tests.rs`
    (`records_under_one_leaf_load_each_block_of_their_path_once`,
    `a_leaf_wider_than_its_root_reference_routes_only_what_the_descent_reaches`)
    with the same answers and load counts;
  * `mutant_depth_keyed_path_is_caught`: a path that reuses whatever block it
    holds at a depth, without comparing references, answers a record of
    another leaf from the wrong leaf; `mutant_leaf_range_shortcut_is_caught`:
    answering from the cached leaf whenever its range holds the record routes
    a record the descent does not reach in a tree whose leaf is wider than
    its root reference (admission checks sibling order, not nesting).
-/

-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/record_serving/access/manifest_routing/route_descent.rs:33-99 sha256:7c456ccc5321d4fe7c33a86f2fb7c42793db9bca4c42ab5d03be238e9ec6bf99
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/record_serving/access/manifest_routing/reader.rs:95-107 sha256:8367ae30e766edc0172e20e18d6ea3cde16a044f2e83ebfc8c02e80f8f95cf48
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/record_serving/access/manifest_routing/reader.rs:284-305 sha256:2ec81cf1edf175e0667f92e189e64ac2d1c3d010b95ca98fa4474f4e7bfe89fe
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/record_serving/access/manifest_routing/reader/selected_inline_route.rs:35-70 sha256:ab936f041357f263f0c0c8e9dce3c87b45547916cc976f71961ff8bec5931172
-- proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/record_serving/access/manifest_routing/route_descent.rs:172-214 sha256:d535713c5ede349bb69f3c7f26539226df9536df5cd372e5f644088194749e05

namespace RoutePathDescent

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

/-- How a descent reads one level: the leaf lookup and the child choice. -/
structure Descent where
  lookup : List (Nat × Nat) → Nat → Option Nat
  pick : List Ref → Nat → Option Ref

abbrev Loader := Ref → Option Block

/-- A result is `none` for a refused load, `some none` for an unrouted record. -/
abbrev Answer := Option (Option Nat)

/-! ## Fresh descent (`ManifestReader::locate`): every level loaded -/

def fresh (D : Descent) (load : Loader) : Nat → Ref → Nat → Answer × Nat
  | 0, _, _ => (some none, 0)
  | n + 1, ref, r =>
    match load ref with
    | none => (none, 1)
    | some (.leaf es) => (some (D.lookup es r), 1)
    | some (.branch cs) =>
      match D.pick cs r with
      | none => (some none, 1)
      | some child => let res := fresh D load n child r; (res.1, res.2 + 1)

def locate (D : Descent) (load : Loader) (fuel : Nat) (root : Ref) (r : Nat) : Answer × Nat :=
  if root.contains r then fresh D load fuel root r else (some none, 0)

/-! ## Kept path (`RoutePath`): a level is loaded only when its reference changed -/

abbrev Path := List (Ref × Block)

def blockAt (load : Loader) (path : Path) (d : Nat) (ref : Ref) : Option Block × Path × Nat :=
  match path[d]? with
  | some (held, b) => if held = ref then (some b, path, 0) else load' path
  | none => load' path
where
  load' (path : Path) : Option Block × Path × Nat :=
    match load ref with
    | none => (none, path, 1)
    | some b => (some b, path.take d ++ [(ref, b)], 1)

def descend (D : Descent) (load : Loader) : Nat → Nat → Ref → Nat → Path → Answer × Path × Nat
  | 0, _, _, _, path => (some none, path, 0)
  | n + 1, d, ref, r, path =>
    let (ob, path₁, c) := blockAt load path d ref
    match ob with
    | none => (none, path₁, c)
    | some (.leaf es) => (some (D.lookup es r), path₁, c)
    | some (.branch cs) =>
      match D.pick cs r with
      | none => (some none, path₁, c)
      | some child =>
        let (res, path₂, c₂) := descend D load n (d + 1) child r path₁
        (res, path₂, c + c₂)

def locateKept (D : Descent) (load : Loader) (fuel : Nat) (root : Ref) (r : Nat) (path : Path) :
    Answer × Path × Nat :=
  if root.contains r then descend D load fuel 0 root r path else (some none, path, 0)

/-- The path holds only blocks the loader returns for their references. -/
def Coherent (load : Loader) (path : Path) : Prop :=
  ∀ (d : Nat) (ref : Ref) (b : Block), path[d]? = some (ref, b) → load ref = some b

theorem coherent_nil (load : Loader) : Coherent load [] := by
  intro d ref b h; simp at h

theorem coherent_take_append (load : Loader) (path : Path) (d : Nat) (ref : Ref) (b : Block)
    (hc : Coherent load path) (hl : load ref = some b) :
    Coherent load (path.take d ++ [(ref, b)]) := by
  intro i ref' b' h
  rw [List.getElem?_append] at h
  split at h
  · rename_i hi
    rw [List.getElem?_take] at h
    split at h
    · exact hc i ref' b' h
    · simp at h
  · rename_i hi
    simp only [List.getElem?_singleton] at h
    split at h
    · simp at h; obtain ⟨rfl, rfl⟩ := h; exact hl
    · simp at h

theorem blockAt_val (load : Loader) (path : Path) (d : Nat) (ref : Ref) (hc : Coherent load path) :
    (blockAt load path d ref).1 = load ref ∧ Coherent load (blockAt load path d ref).2.1 := by
  have hload : ∀ p, Coherent load p →
      (blockAt.load' load d ref p).1 = load ref ∧ Coherent load (blockAt.load' load d ref p).2.1 := by
    intro p hp
    unfold blockAt.load'
    cases h : load ref with
    | none => exact ⟨rfl, hp⟩
    | some b => exact ⟨rfl, coherent_take_append load p d ref b hp h⟩
  unfold blockAt
  split
  · rename_i held b hget
    split
    · rename_i heq
      subst heq
      exact ⟨(hc d held b hget).symm, hc⟩
    · exact hload path hc
  · exact hload path hc

/-- A kept path answers exactly as a fresh descent and stays coherent. -/
theorem kept_eq_fresh (D : Descent) (load : Loader) :
    ∀ (fuel d : Nat) (ref : Ref) (r : Nat) (path : Path), Coherent load path →
      (descend D load fuel d ref r path).1 = (fresh D load fuel ref r).1 ∧
      Coherent load (descend D load fuel d ref r path).2.1 := by
  intro fuel
  induction fuel with
  | zero => intro d ref r path hc; exact ⟨rfl, hc⟩
  | succ n ih =>
    intro d ref r path hc
    obtain ⟨hv, hc₁⟩ := blockAt_val load path d ref hc
    unfold descend fresh
    revert hv hc₁
    generalize blockAt load path d ref = bp
    obtain ⟨ob, path₁, c⟩ := bp
    intro hv hc₁
    simp only at hv hc₁
    subst hv
    cases load ref with
    | none => exact ⟨rfl, hc₁⟩
    | some b =>
      cases b with
      | leaf es => exact ⟨rfl, hc₁⟩
      | branch cs =>
        simp only
        cases D.pick cs r with
        | none => exact ⟨rfl, hc₁⟩
        | some child =>
          obtain ⟨h1, h2⟩ := ih (d + 1) child r path₁ hc₁
          exact ⟨h1, h2⟩

theorem locateKept_eq_locate (D : Descent) (load : Loader) (fuel : Nat) (root : Ref) (r : Nat)
    (path : Path) (hc : Coherent load path) :
    (locateKept D load fuel root r path).1 = (locate D load fuel root r).1 ∧
    Coherent load (locateKept D load fuel root r path).2.1 := by
  unfold locateKept locate
  split
  · exact kept_eq_fresh D load fuel 0 root r path hc
  · exact ⟨rfl, hc⟩

/-! ## Record sequences: the remap loop of one copied page -/

def runKept (D : Descent) (load : Loader) (fuel : Nat) (root : Ref) :
    List Nat → Path → List Answer × Nat
  | [], _ => ([], 0)
  | r :: rs, path =>
    let (a, path', c) := locateKept D load fuel root r path
    let (as, c') := runKept D load fuel root rs path'
    (a :: as, c + c')

def runFresh (D : Descent) (load : Loader) (fuel : Nat) (root : Ref) : List Nat → List Answer × Nat
  | [] => ([], 0)
  | r :: rs =>
    let (a, c) := locate D load fuel root r
    let (as, c') := runFresh D load fuel root rs
    (a :: as, c + c')

theorem runKept_eq_runFresh (D : Descent) (load : Loader) (fuel : Nat) (root : Ref) :
    ∀ (rs : List Nat) (path : Path), Coherent load path →
      (runKept D load fuel root rs path).1 = (runFresh D load fuel root rs).1 := by
  intro rs
  induction rs with
  | nil => intro path _; rfl
  | cons r rs ih =>
    intro path hc
    obtain ⟨h1, h2⟩ := locateKept_eq_locate D load fuel root r path hc
    unfold runKept runFresh
    revert h1 h2
    generalize locateKept D load fuel root r path = k
    obtain ⟨a, path', c⟩ := k
    intro h1 h2
    simp only at h1 h2 ⊢
    rw [h1, ih path' h2]

/-! ## Loads -/

/-- The references a fresh descent visits, root first. -/
def visits (D : Descent) (load : Loader) : Nat → Ref → Nat → List Ref
  | 0, _, _ => []
  | n + 1, ref, r =>
    match load ref with
    | some (.branch cs) =>
      match D.pick cs r with
      | some child => ref :: visits D load n child r
      | none => [ref]
    | _ => [ref]

theorem fresh_loads_every_level (D : Descent) (load : Loader) :
    ∀ (fuel : Nat) (ref : Ref) (r : Nat),
      (fresh D load fuel ref r).2 = (visits D load fuel ref r).length := by
  intro fuel
  induction fuel with
  | zero => intro ref r; rfl
  | succ n ih =>
    intro ref r
    unfold fresh visits
    cases load ref with
    | none => rfl
    | some b =>
      cases b with
      | leaf es => rfl
      | branch cs =>
        simp only
        cases D.pick cs r with
        | none => rfl
        | some child => simp only [List.length_cons]; rw [ih child r]

theorem blockAt_loads_le (load : Loader) (path : Path) (d : Nat) (ref : Ref) :
    (blockAt load path d ref).2.2 ≤ 1 := by
  unfold blockAt blockAt.load'
  split
  · split
    · simp
    · cases load ref <;> simp
  · cases load ref <;> simp

theorem kept_loads_le_fresh (D : Descent) (load : Loader) :
    ∀ (fuel d : Nat) (ref : Ref) (r : Nat) (path : Path), Coherent load path →
      (descend D load fuel d ref r path).2.2 ≤ (fresh D load fuel ref r).2 := by
  intro fuel
  induction fuel with
  | zero => intro d ref r path _; simp [descend, fresh]
  | succ n ih =>
    intro d ref r path hc
    obtain ⟨hv, hc₁⟩ := blockAt_val load path d ref hc
    have hle := blockAt_loads_le load path d ref
    unfold descend fresh
    revert hv hc₁ hle
    generalize blockAt load path d ref = bp
    obtain ⟨ob, path₁, c⟩ := bp
    intro hv hc₁ hle
    simp only at hv hc₁ hle
    subst hv
    cases load ref with
    | none => simpa using hle
    | some b =>
      cases b with
      | leaf es => simpa using hle
      | branch cs =>
        simp only
        cases D.pick cs r with
        | none => simpa using hle
        | some child =>
          have hrec := ih (d + 1) child r path₁ hc₁
          rcases hdesc : descend D load n (d + 1) child r path₁ with ⟨res, path₂, c₂⟩
          simp only [hdesc] at hrec ⊢
          omega

/-- The path holds `refs` from depth `d` down. -/
def Holds (path : Path) (d : Nat) : List Ref → Prop
  | [] => True
  | ref :: refs => (∃ b, path[d]? = some (ref, b)) ∧ Holds path (d + 1) refs

/-- A record whose descent visits references the path already holds loads
nothing: the records of one copied page share their path. -/
theorem shared_path_loads_nothing (D : Descent) (load : Loader) :
    ∀ (fuel d : Nat) (ref : Ref) (r : Nat) (path : Path), Coherent load path →
      Holds path d (visits D load fuel ref r) →
      (descend D load fuel d ref r path).2.2 = 0 := by
  intro fuel
  induction fuel with
  | zero => intro d ref r path _ _; rfl
  | succ n ih =>
    intro d ref r path hc hh
    unfold visits at hh
    have hheld : ∃ b, path[d]? = some (ref, b) := by
      revert hh
      cases load ref with
      | none => exact fun h => h.1
      | some b =>
        cases b with
        | leaf es => exact fun h => h.1
        | branch cs =>
          simp only
          cases D.pick cs r with
          | none => exact fun h => h.1
          | some child => exact fun h => h.1
    obtain ⟨b, hget⟩ := hheld
    have hl : load ref = some b := hc d ref b hget
    have hblock : blockAt load path d ref = (some b, path, 0) := by
      unfold blockAt; rw [hget]; simp
    unfold descend
    rw [hblock]
    simp only
    cases b with
    | leaf es => rfl
    | branch cs =>
      simp only
      cases hp : D.pick cs r with
      | none => rfl
      | some child =>
        simp only
        rw [hl] at hh
        simp only [hp] at hh
        have := ih (d + 1) child r path hc hh.2
        simp only [this]

/-! ## Conformance vectors (`route_descent/tests.rs`) -/

/-- Partition point on sorted children, then the containment filter. -/
def rustDescent : Descent where
  lookup es r := (es.find? (fun e => e.1 == r)).map (·.2)
  pick cs r := (cs.find? (fun c => !decide (c.last < r))).filter (fun c => c.contains r)

def entries (ordinals : List Nat) : Block := .leaf (ordinals.map fun o => (o, o))

/-- `Tree::new(&[&[1, 2, 3, 4, 5], &[7, 8]], None)`: a root branch over two leaves. -/
def oneLeafLeft : Ref := ⟨2, 1, 5⟩
def oneLeafRight : Ref := ⟨3, 7, 8⟩
def oneLeafRoot : Ref := ⟨1, 1, 8⟩
def oneLeafLoad : Loader := fun ref =>
  match ref.block with
  | 1 => some (.branch [oneLeafLeft, oneLeafRight])
  | 2 => some (entries [1, 2, 3, 4, 5])
  | 3 => some (entries [7, 8])
  | _ => none
def oneLeaf : Ref × Loader := (oneLeafRoot, oneLeafLoad)

theorem vector_shared_leaf_loads_root_and_leaf_once :
    (runKept rustDescent oneLeaf.2 4 oneLeaf.1 [1, 2, 4, 5, 3] []).2 = 2 ∧
    (runKept rustDescent oneLeaf.2 4 oneLeaf.1 [1, 2, 4, 5, 3, 8] []).2 = 3 ∧
    (runFresh rustDescent oneLeaf.2 4 oneLeaf.1 [1, 2, 4, 5, 3]).2 = 10 := by
  decide

theorem vector_shared_leaf_answers :
    (runKept rustDescent oneLeaf.2 4 oneLeaf.1 [1, 2, 4, 5, 3, 8, 6] []).1 =
      [some (some 1), some (some 2), some (some 4), some (some 5), some (some 3),
        some (some 8), some none] := by
  decide

/-- `Tree::new(&[&[2, 3], &[6, 8, 9]], Some((2, 7)))`: the right leaf is wider
than the root reference above it. -/
def wideLeafRight : Ref := ⟨3, 6, 9⟩
def wideLeafLoad : Loader := fun ref =>
  match ref.block with
  | 1 => some (.branch [⟨2, 2, 3⟩, wideLeafRight])
  | 2 => some (entries [2, 3])
  | 3 => some (entries [6, 8, 9])
  | _ => none
def wideLeaf : Ref × Loader := (⟨1, 2, 7⟩, wideLeafLoad)

theorem vector_wide_leaf_routes_only_what_the_descent_reaches :
    (runKept rustDescent wideLeaf.2 4 wideLeaf.1 [6, 8] []).1 = [some (some 6), some none] ∧
    (runFresh rustDescent wideLeaf.2 4 wideLeaf.1 [6, 8]).1 = [some (some 6), some none] := by
  decide

/-! ## Mutants -/

/-- A path keyed by depth alone: whatever it holds at `d` is reused. -/
def blockAtDepthKeyed (load : Loader) (path : Path) (d : Nat) (ref : Ref) : Option Block × Path :=
  match path[d]? with
  | some (_, b) => (some b, path)
  | none =>
    match load ref with
    | none => (none, path)
    | some b => (some b, path.take d ++ [(ref, b)])

def descendDepthKeyed (D : Descent) (load : Loader) : Nat → Nat → Ref → Nat → Path → Answer × Path
  | 0, _, _, _, path => (some none, path)
  | n + 1, d, ref, r, path =>
    let (ob, path₁) := blockAtDepthKeyed load path d ref
    match ob with
    | none => (none, path₁)
    | some (.leaf es) => (some (D.lookup es r), path₁)
    | some (.branch cs) =>
      match D.pick cs r with
      | none => (some none, path₁)
      | some child => descendDepthKeyed D load n (d + 1) child r path₁

theorem mutant_depth_keyed_path_is_caught :
    let after := (descendDepthKeyed rustDescent oneLeaf.2 4 0 oneLeaf.1 2 []).2
    (descendDepthKeyed rustDescent oneLeaf.2 4 0 oneLeaf.1 8 after).1 ≠
      (locate rustDescent oneLeaf.2 4 oneLeaf.1 8).1 := by
  decide

/-- Answering from the held leaf whenever the leaf's range holds the record. -/
def leafRangeShortcut (D : Descent) (load : Loader) (fuel : Nat) (root : Ref) (held : Ref × Block)
    (r : Nat) : Answer :=
  match held with
  | (ref, .leaf es) => if ref.contains r then some (D.lookup es r) else (locate D load fuel root r).1
  | _ => (locate D load fuel root r).1

theorem mutant_leaf_range_shortcut_is_caught :
    leafRangeShortcut rustDescent wideLeaf.2 4 wideLeaf.1 (wideLeafRight, entries [6, 8, 9]) 8 ≠
      (locate rustDescent wideLeaf.2 4 wideLeaf.1 8).1 := by
  decide

end RoutePathDescent
