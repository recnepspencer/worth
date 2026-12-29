/-
Why a relational checkpoint may keep only page handles, and why reading
them back is the same read.

`worth_relational::PagedTreeStore` implements `worth_ptree::NodeStore` over
`worth_store::PagedNodeStore`. A checkpoint calls `PTree::flush`, which
persists every node built in memory since the last checkpoint, bottom-up,
writing each branch page with its children's handles as the page's links,
and never descends into a child that is already a handle. The checkpoint
then replaces the tree by its root handle (`PTree::from_cold_root`), so
nothing it built stays resident, and the store's frame cache alone decides
what is in memory.

The model is a binary search tree whose links are either a node built in
memory or a page handle carrying the child's cached entry count, and a
store of pages addressed by handle whose branch pages hold only their
children's handles. It proves:

* (a) flush reachability closure: every handle the flushed tree held is
  reachable from the new root through page links (`flush_reaches`), the
  flush only appends pages (`flush_prefix`), and a well-formed store stays
  well-formed with every reachable page in it (`flush_closed`,
  `reach_in_store`) — the set `worth_store::ReclamationSafety` retains for
  the root covers everything the tree can read;
* (b) no-pin residency: a flush persists exactly the nodes built in
  memory, never a stored one (`flush_persists_dirty`), and a read leaves
  the tree it read exactly as resident as it was (`read_keeps_residency`),
  so a checkpointed tree holds no node in memory however much it is read
  (`checkpoint_reads_stay_cold`);
* (c) cold-reopen read equivalence: reading the checkpoint's root answers
  what the in-memory tree answered, loading at most its height in pages
  (`cold_read_equivalence`), and its length is the cached one, read with no
  load (`checkpoint_size`).

Conformance: `refinementVector` lists five measurements of a sample tree
that production must reproduce for real trees of several sizes (see
`courts/cad-graph-court/tests/suite/paged_checkpoints.rs`, which parses it
out of this file): pages a second flush persists, length drift across a
reopen, total distance of each key's load count from the height, keys whose
cold read differs from the in-memory read, and the distance between the
pages a full scan of the reopened tree loads and the pages the flush
persisted.
-/

/- Assumptions & Code-Path Map
System guarantee: a checkpoint's root handle reaches every page the tree can
read, a checkpointed tree stays cold however much it is read, and reading
the checkpoint answers what the in-memory tree answered
(`flush_reaches`, `checkpoint_reads_stay_cold`, `cold_read_equivalence`).

Assumptions:
  A1 A flush persists dirty nodes bottom-up and never descends into a handle:
     `PTree::flush` (crates/worth-ptree/src/flush.rs).
  A2 The checkpoint replaces the tree by its root handle:
     `PTree::from_cold_root` (crates/worth-ptree/src/tree.rs) called by the
     relational checkpoint over `PagedTreeStore`
     (crates/worth-relational/src/pages/mod.rs).
  A3 Environment: the page store returns what was written under a handle
     (`worth_store::PagedNodeStore`, crash safety in
     proofs/quint/store/UnifiedCheckpoint.qnt).
  Reachability: `refinementVector` is measured on real trees by
  courts/cad-graph-court/tests/suite/paged_checkpoints.rs.

Modeled Rust paths: crates/worth-ptree/src/flush.rs, crates/worth-ptree/src/tree.rs,
  crates/worth-relational/src/pages/mod.rs.

Unmodeled Rust paths: balancing and node splitting, frame cache eviction
  (crates/worth-store/src/cache/**), page slot reuse after retirement,
  concurrent readers during a checkpoint.

Rust witnesses:
  courts/cad-graph-court/tests/suite/paged_checkpoints.rs::real_paged_trees_measure_as_the_refinement_model_does
-/

namespace PagedTreeStoreRefinement

/-- A tree link: a node built in memory, or a stored page's handle with the
entry count its parent caches. -/
inductive Tree where
  | leaf (entries : List (Nat × Nat))
  | branch (sep : Nat) (left right : Tree)
  | cold (handle : Nat) (len : Nat)

/-- A stored page. A branch page names its children only by handle: they
are the page's links. -/
inductive Page where
  | leaf (entries : List (Nat × Nat))
  | branch (sep : Nat) (left right : Nat)
  deriving DecidableEq

/-- Pages by handle. -/
abbrev Store := List Page

def lookup (es : List (Nat × Nat)) (k : Nat) : Option Nat :=
  (es.find? (fun e => e.1 == k)).map (·.2)

/-- The entry count, from cached counts: it takes no store. -/
def size : Tree → Nat
  | .leaf es => es.length
  | .branch _ l r => size l + size r
  | .cold _ n => n

/-- Nodes held in memory. -/
def resident : Tree → Nat
  | .leaf _ => 1
  | .branch _ l r => resident l + resident r + 1
  | .cold _ _ => 0

/-- Handles the tree holds. -/
def handles : Tree → List Nat
  | .leaf _ => []
  | .branch _ l r => handles l ++ handles r
  | .cold h _ => [h]

def height : Tree → Nat
  | .leaf _ => 1
  | .branch _ l r => max (height l) (height r) + 1
  | .cold _ _ => 0

/-- `PTree::flush`: persists children first, then the node linking their
handles; a stored child is kept as it is. Answers the store and the root's
handle. -/
def flush (s : Store) : Tree → Store × Nat
  | .leaf es => (s ++ [.leaf es], s.length)
  | .branch k l r =>
    ((flush (flush s l).1 r).1 ++ [.branch k (flush s l).2 (flush (flush s l).1 r).2],
     (flush (flush s l).1 r).1.length)
  | .cold h _ => (s, h)

/-- What a checkpoint keeps: the store and the root as a cold link. -/
def checkpoint (s : Store) (t : Tree) : Store × Tree :=
  ((flush s t).1, .cold (flush s t).2 (size t))

/-- A read through stored pages from `h`: the value and the pages loaded.
`fuel` bounds the descent. -/
def getCold (s : Store) : Nat → Nat → Nat → Option (Option Nat × Nat)
  | 0, _, _ => none
  | fuel + 1, h, k =>
    match s[h]? with
    | some (.leaf es) => some (lookup es k, 1)
    | some (.branch sep l r) =>
      (getCold s fuel (if k < sep then l else r) k).map fun p => (p.1, p.2 + 1)
    | none => none

/-- `PTree::get`: the value, the pages loaded, and the tree the reader
holds afterwards. A stored link stays a stored link. -/
def getTree (s : Store) (fuel : Nat) : Tree → Nat → Option (Option Nat × Nat × Tree)
  | .leaf es, k => some (lookup es k, 0, .leaf es)
  | .branch sep l r, k =>
    if k < sep then (getTree s fuel l k).map fun p => (p.1, p.2.1, .branch sep p.2.2 r)
    else (getTree s fuel r k).map fun p => (p.1, p.2.1, .branch sep l p.2.2)
  | .cold h n, k => (getCold s fuel h k).map fun p => (p.1, p.2, .cold h n)

/-- The read of a tree built in memory. -/
def find : Tree → Nat → Option Nat
  | .leaf es, k => lookup es k
  | .branch sep l r, k => if k < sep then find l k else find r k
  | .cold _ _, _ => none

/-- Every page reached reading the whole tree under `h`. -/
def scanLoads (s : Store) : Nat → Nat → Nat
  | 0, _ => 0
  | fuel + 1, h =>
    match s[h]? with
    | some (.leaf _) => 1
    | some (.branch _ l r) => scanLoads s fuel l + scanLoads s fuel r + 1
    | none => 0

/-- `d` is reachable from `h` through page links. -/
inductive Reach (s : Store) : Nat → Nat → Prop where
  | here (h : Nat) : Reach s h h
  | left {h k l r d : Nat} : s[h]? = some (Page.branch k l r) → Reach s l d → Reach s h d
  | right {h k l r d : Nat} : s[h]? = some (Page.branch k l r) → Reach s r d → Reach s h d

/-- Every branch page links only to pages written before it. -/
abbrev WF (s : Store) : Prop :=
  ∀ h k l r, s[h]? = some (Page.branch k l r) → l < h ∧ r < h

/-- Every handle the tree holds names a stored page. -/
abbrev Valid (s : Store) (t : Tree) : Prop := ∀ c ∈ handles t, c < s.length

/-! ### Store growth -/

theorem get?_snoc (s : Store) (p : Page) (h : Nat) :
    (s ++ [p])[h]? = if h < s.length then s[h]? else if h = s.length then some p else none := by
  by_cases lt : h < s.length
  · simp [lt, List.getElem?_append_left lt]
  · by_cases eq : h = s.length
    · subst eq; simp
    · simp only [lt, eq, ↓reduceIte]
      rw [List.getElem?_append_right (by omega)]
      cases e : h - s.length with
      | zero => omega
      | succ n => simp

theorem get?_of_prefix {s s' : Store} (p : s <+: s') {h : Nat} {page : Page}
    (e : s[h]? = some page) : s'[h]? = some page := by
  obtain ⟨t, rfl⟩ := p
  by_cases lt : h < s.length
  · rw [List.getElem?_append_left lt]; exact e
  · rw [List.getElem?_eq_none (by omega)] at e; cases e

theorem flush_prefix (s : Store) (t : Tree) : s <+: (flush s t).1 := by
  induction t generalizing s with
  | leaf es => exact List.prefix_append s _
  | branch k l r ihl ihr =>
    exact (ihl s).trans ((ihr _).trans (List.prefix_append _ _))
  | cold h n => exact List.prefix_refl s

theorem Reach.mono {s s' : Store} (p : s <+: s') {a b : Nat} : Reach s a b → Reach s' a b := by
  intro r
  induction r with
  | here h => exact .here h
  | left e _ ih => exact .left (get?_of_prefix p e) ih
  | right e _ ih => exact .right (get?_of_prefix p e) ih

/-! ### (a) Flush reachability closure -/

theorem flush_root_page (s : Store) (k : Nat) (l r : Tree) :
    (flush s (.branch k l r)).1[(flush s (.branch k l r)).2]? =
      some (.branch k (flush s l).2 (flush (flush s l).1 r).2) := by
  simp [flush]

theorem flush_reaches (s : Store) (t : Tree) :
    ∀ c ∈ handles t, Reach (flush s t).1 (flush s t).2 c := by
  induction t generalizing s with
  | leaf es => simp [handles]
  | cold h n =>
    intro c hc
    simp only [handles, List.mem_singleton] at hc
    subst hc
    exact .here _
  | branch k l r ihl ihr =>
    intro c hc
    simp only [handles, List.mem_append] at hc
    have top := flush_root_page s k l r
    rcases hc with hc | hc
    · exact .left top ((ihl s c hc).mono ((flush_prefix _ r).trans (List.prefix_append _ _)))
    · exact .right top ((ihr _ c hc).mono (List.prefix_append _ _))

theorem flush_closed (s : Store) (t : Tree) (wf : WF s) (valid : Valid s t) :
    WF (flush s t).1 ∧ (flush s t).2 < (flush s t).1.length := by
  induction t generalizing s with
  | leaf es =>
    refine ⟨?_, by simp [flush]⟩
    intro h k l r e
    simp only [flush, get?_snoc] at e
    split at e
    · exact wf h k l r e
    · split at e <;> cases e
  | cold h n =>
    exact ⟨wf, valid h (by simp [handles])⟩
  | branch k l r ihl ihr =>
    have vl : Valid s l := fun c hc => valid c (by simp [handles, hc])
    obtain ⟨wf1, lt1⟩ := ihl s wf vl
    have grow := (flush_prefix s l).length_le
    have vr : Valid (flush s l).1 r := fun c hc =>
      Nat.lt_of_lt_of_le (valid c (by simp [handles, hc])) grow
    obtain ⟨wf2, lt2⟩ := ihr _ wf1 vr
    have grow2 := (flush_prefix (flush s l).1 r).length_le
    refine ⟨?_, by simp [flush]⟩
    intro h k' l' r' e
    simp only [flush, get?_snoc] at e
    split at e
    · exact wf2 h k' l' r' e
    · split at e
      · cases e; subst_vars; omega
      · cases e

theorem reach_in_store {s : Store} (wf : WF s) {a b : Nat} (r : Reach s a b) :
    a < s.length → b < s.length := by
  induction r with
  | here h => exact id
  | left e _ ih =>
    intro lt
    exact ih (Nat.lt_trans (wf _ _ _ _ e).1 lt)
  | right e _ ih =>
    intro lt
    exact ih (Nat.lt_trans (wf _ _ _ _ e).2 lt)

/-! ### (b) No-pin residency -/

theorem flush_persists_dirty (s : Store) (t : Tree) :
    (flush s t).1.length = s.length + resident t := by
  induction t generalizing s with
  | leaf es => simp [flush, resident]
  | branch k l r ihl ihr => simp [flush, resident, ihl, ihr]; omega
  | cold h n => simp [flush, resident]

theorem read_keeps_residency (s : Store) (fuel : Nat) (t : Tree) (k : Nat)
    {v : Option Nat} {n : Nat} {t' : Tree} (e : getTree s fuel t k = some (v, n, t')) :
    resident t' = resident t := by
  induction t generalizing v n t' with
  | leaf es => simp [getTree] at e; obtain ⟨_, _, rfl⟩ := e; rfl
  | cold h m =>
    simp only [getTree, Option.map_eq_some_iff] at e
    obtain ⟨_, _, e⟩ := e
    cases e; rfl
  | branch sep l r ihl ihr =>
    simp only [getTree] at e
    split at e
    · simp only [Option.map_eq_some_iff] at e
      obtain ⟨⟨v', n', l'⟩, el, e⟩ := e
      cases e
      simp [resident, ihl el]
    · simp only [Option.map_eq_some_iff] at e
      obtain ⟨⟨v', n', r'⟩, er, e⟩ := e
      cases e
      simp [resident, ihr er]

theorem checkpoint_reads_stay_cold (s : Store) (t : Tree) (fuel k : Nat)
    {v : Option Nat} {n : Nat} {t' : Tree}
    (e : getTree (checkpoint s t).1 fuel (checkpoint s t).2 k = some (v, n, t')) :
    resident t' = 0 :=
  (read_keeps_residency _ _ _ _ e).trans rfl

/-! ### (c) Cold-reopen read equivalence and load bound -/

theorem getCold_of_prefix {s s' : Store} (p : s <+: s') (fuel : Nat) :
    ∀ {h k : Nat} {x : Option Nat × Nat}, getCold s fuel h k = some x → getCold s' fuel h k = some x := by
  induction fuel with
  | zero => intro h k x e; simp [getCold] at e
  | succ f ih =>
    intro h k x e
    simp only [getCold] at e ⊢
    cases hp : s[h]? with
    | none => simp [hp] at e
    | some page =>
      rw [get?_of_prefix p hp]
      rw [hp] at e
      cases page with
      | leaf es => exact e
      | branch sep l r =>
        simp only [Option.map_eq_some_iff] at e ⊢
        obtain ⟨y, ey, rfl⟩ := e
        exact ⟨y, ih ey, rfl⟩

theorem getCold_of_fuel {s : Store} (fuel : Nat) :
    ∀ {fuel' h k : Nat} {x : Option Nat × Nat}, fuel ≤ fuel' →
      getCold s fuel h k = some x → getCold s fuel' h k = some x := by
  induction fuel with
  | zero => intro _ h k x _ e; simp [getCold] at e
  | succ f ih =>
    intro fuel' h k x le e
    obtain ⟨g, rfl⟩ : ∃ g, fuel' = g + 1 := ⟨fuel' - 1, by omega⟩
    simp only [getCold] at e ⊢
    cases hp : s[h]? with
    | none => simp [hp] at e
    | some page =>
      rw [hp] at e
      cases page with
      | leaf es => exact e
      | branch sep l r =>
        simp only [Option.map_eq_some_iff] at e ⊢
        obtain ⟨y, ey, rfl⟩ := e
        exact ⟨y, ih (by omega) ey, rfl⟩

/-- A tree built wholly in memory reads back from its flushed root exactly
as it read before, loading at most its height in pages. -/
theorem flush_read_equivalence (s : Store) (t : Tree) (k : Nat) (built : handles t = []) :
    ∃ n, getCold (flush s t).1 (height t) (flush s t).2 k = some (find t k, n) ∧ n ≤ height t := by
  induction t generalizing s with
  | leaf es => exact ⟨1, by simp [flush, getCold, find, height], by simp [height]⟩
  | cold h m => simp [handles] at built
  | branch sep l r ihl ihr =>
    simp only [handles, List.append_eq_nil_iff] at built
    obtain ⟨nl, el, le_l⟩ := ihl s built.1
    obtain ⟨nr, er, le_r⟩ := ihr (flush s l).1 built.2
    have pl : (flush s l).1 <+: (flush s (.branch sep l r)).1 :=
      (flush_prefix _ r).trans (List.prefix_append _ _)
    have pr : (flush (flush s l).1 r).1 <+: (flush s (.branch sep l r)).1 :=
      List.prefix_append _ _
    simp only [height, getCold, flush_root_page, find]
    by_cases lt : k < sep
    · refine ⟨nl + 1, ?_, by omega⟩
      simp only [lt, ↓reduceIte, Option.map_eq_some_iff]
      exact ⟨_, getCold_of_fuel _ (by omega) (getCold_of_prefix pl _ el), rfl⟩
    · refine ⟨nr + 1, ?_, by omega⟩
      simp only [lt, ↓reduceIte, Option.map_eq_some_iff]
      exact ⟨_, getCold_of_fuel _ (by omega) (getCold_of_prefix pr _ er), rfl⟩

theorem cold_read_equivalence (s : Store) (t : Tree) (k : Nat) (built : handles t = []) :
    ∃ n, getTree (checkpoint s t).1 (height t) (checkpoint s t).2 k =
      some (find t k, n, (checkpoint s t).2) ∧ n ≤ height t := by
  obtain ⟨n, e, le⟩ := flush_read_equivalence s t k built
  exact ⟨n, by simp [checkpoint, getTree, e], le⟩

theorem checkpoint_size (s : Store) (t : Tree) : size (checkpoint s t).2 = size t := rfl

/-! ### Conformance vector -/

/-- Two leaves under one separator: height 2, three nodes. -/
def sample : Tree :=
  .branch 2 (.leaf [(0, 10), (1, 11)]) (.leaf [(2, 12), (3, 13)])

def dist (a b : Nat) : Nat := (a - b) + (b - a)

def loadsOf : Option (Option Nat × Nat × Tree) → Nat
  | some (_, n, _) => n
  | none => 0

def valueOf : Option (Option Nat × Nat × Tree) → Option (Option Nat)
  | some (v, _, _) => some v
  | none => none

/-- The keys read: every stored key and two absent ones. -/
def keys : List Nat := [0, 1, 2, 3, 4, 7]

def measure (t : Tree) : List Nat :=
  let (s, root) := checkpoint [] t
  let read k := getTree s (height t) root k
  [ (flush s root).1.length - s.length,
    dist (size root) (size t),
    (keys.map fun k => dist (loadsOf (read k)) (height t)).foldr (· + ·) 0,
    (keys.filter fun k => valueOf (read k) != some (find t k)).length,
    dist (scanLoads s (height t) (flush [] t).2) (resident t) ]

def refinementVector : Array Nat := #[0, 0, 0, 0, 0]

theorem refinement_vector_conforms : measure sample = refinementVector.toList := by decide

end PagedTreeStoreRefinement
