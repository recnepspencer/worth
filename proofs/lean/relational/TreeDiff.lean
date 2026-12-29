/-
Why `PTree::diff` may skip a subtree both trees link, and only such a
subtree, and still report every inserted, updated and removed entry.

`worth_ptree::PTree::diff` walks two trees side by side in key order. Each
side offers, at its front, either one entry or one whole child subtree. When
both fronts are the same subtree — the same resident node or the same store
handle — both are skipped without loading them. Otherwise one front subtree
is opened in place of itself (which one is an efficiency choice), or entries
are matched by key as in a merge join. The skip is sound because a link
names one immutable node: two equal links hold equal entries. A summary does
not name a node: two different subtrees can hold as many entries, and a
delete never raises a newest stamp, so pruning on equal summaries misses
updates and deletes (see `mutants.py`).

The model: a tree is a leaf of entries or a node of children, each with an
identity; `Addressed c` says every subtree with identity `i` holds exactly
the entries `c i` (content addressing, what a node store guarantees). `diff`
is the walk, parameterized by any choice of which differing subtree to open.

Conformance: `diffVector` lists edits of one fixed 32-entry tree with the
change the model's walk reports for each.
`crates/worth-ptree/tests/suite/tree_diff.rs` replays every row through
`PTree::edit_batch` and `PTree::diff` and requires production to report exactly the
listed change.
-/

/- Assumptions & Code-Path Map
System guarantee: the structural walk reports exactly the merge-join diff of
the two trees' entries (`diff_exact`); on strictly ascending entries that is
exactly the keys whose value differs, with both values (`diff_is_map_diff`).

Assumptions:
  A1 Equal identities hold equal entries: `Addressed`. Production: a resident
     node is immutable behind its `Arc` (crates/worth-ptree/src/node/child.rs,
     `Link::Resident`), and a store handle names one persisted page
     (`NodeStore::Handle`, `PartialEq`). Killed by the summary-pruning
     mutants in `mutants.py`, which skip on equal entry counts or equal
     newest values instead of equal identities.
  A2 An entry before the other side's front subtree is unmatched there:
     `first` is the subtree's least key, production's cached `Child::first`.
     Killed by the mutant that reports such an entry as inserted.
  A3 Keys are strictly ascending within each tree (`Sorted`), what
     `Node::leaf`/`Node::branch` admit: used only by `diff_is_map_diff`.
  Reachability: `diff_vector_conforms` evaluates the walk on concrete
  shared trees by `decide`, with skipped, opened and matched fronts.

Modeled Rust paths: crates/worth-ptree/src/diff.rs (`PTree::diff`, `decide`,
  `Side::expand`, `same`).

Unmodeled Rust paths: which differing subtree is opened (any choice is
  modeled by `pol`); node loads and their failures; the O(k log N) visit
  bound (pinned by courts/cad-graph-court row_layout_costs and the
  worth-ptree tree_diff suite); worth-relational's expansion of entity
  bundles into aspect changes (EntityBundle.lean).

Rust witnesses:
  crates/worth-ptree/tests/suite/tree_diff.rs::the_structural_diff_matches_the_lean_tree_diff_vector
-/

namespace TreeDiff

structure Entry where
  key : Nat
  val : Nat
  deriving DecidableEq, Repr

inductive Tree where
  | leaf (id : Nat) (entries : List Entry)
  | node (id : Nat) (children : List Tree)

def Tree.id : Tree → Nat
  | .leaf i _ => i
  | .node i _ => i

mutual
def Tree.flat : Tree → List Entry
  | .leaf _ es => es
  | .node _ cs => flatAll cs
def flatAll : List Tree → List Entry
  | [] => []
  | t :: ts => t.flat ++ flatAll ts
end

mutual
def Tree.size : Tree → Nat
  | .leaf _ es => es.length + 1
  | .node _ cs => sizeAll cs + 1
def sizeAll : List Tree → Nat
  | [] => 0
  | t :: ts => t.size + sizeAll ts
end

mutual
/-- Every subtree with identity `i` holds exactly the entries `c i`. -/
def Addressed (c : Nat → List Entry) : Tree → Prop
  | .leaf i es => c i = es
  | .node i cs => c i = flatAll cs ∧ AllAddressed c cs
def AllAddressed (c : Nat → List Entry) : List Tree → Prop
  | [] => True
  | t :: ts => Addressed c t ∧ AllAddressed c ts
end

theorem addressed_flat {c : Nat → List Entry} {t : Tree} (h : Addressed c t) : c t.id = t.flat := by
  cases t with
  | leaf i es => simpa [Addressed, Tree.id, Tree.flat] using h
  | node i cs =>
    simp only [Addressed] at h
    simpa [Tree.id, Tree.flat] using h.1

/-- One side's front: an entry, or a whole subtree. -/
inductive Item where
  | entry (e : Entry)
  | sub (t : Tree)

def Item.flat : Item → List Entry
  | .entry e => [e]
  | .sub t => t.flat

def flatItems : List Item → List Entry
  | [] => []
  | i :: is => i.flat ++ flatItems is

def Item.size : Item → Nat
  | .entry _ => 1
  | .sub t => t.size

def sizeItems : List Item → Nat
  | [] => 0
  | i :: is => i.size + sizeItems is

def ItemAddressed (c : Nat → List Entry) : Item → Prop
  | .entry _ => True
  | .sub t => Addressed c t

/-- A subtree opened in place of itself. -/
def expand : Tree → List Item
  | .leaf _ es => es.map .entry
  | .node _ cs => cs.map .sub

/-- The subtree's least key, as a branch caches it beside each child. -/
def first (t : Tree) : Nat :=
  match t.flat with
  | [] => 0
  | e :: _ => e.key

structure Change where
  key : Nat
  old : Option Nat
  new : Option Nat
  deriving DecidableEq, Repr

def removed (e : Entry) : Change := ⟨e.key, some e.val, none⟩
def inserted (e : Entry) : Change := ⟨e.key, none, some e.val⟩
def matched (x y : Entry) : List Change :=
  if x.val = y.val then [] else [⟨x.key, some x.val, some y.val⟩]

/-- The merge-join diff of two entry lists. -/
def mapDiff : List Entry → List Entry → List Change
  | [], ys => ys.map inserted
  | x :: xs, [] => removed x :: mapDiff xs []
  | x :: xs, y :: ys =>
    if x.key < y.key then removed x :: mapDiff xs (y :: ys)
    else if y.key < x.key then inserted y :: mapDiff (x :: xs) ys
    else matched x y ++ mapDiff xs ys
termination_by xs ys => xs.length + ys.length

theorem size_expand (t : Tree) : sizeItems (expand t) + 1 = t.size := by
  cases t with
  | leaf i es =>
    simp only [expand, Tree.size]
    induction es with
    | nil => rfl
    | cons e es ih => simp [sizeItems, Item.size] at *; omega
  | node i cs =>
    simp only [expand, Tree.size]
    induction cs with
    | nil => rfl
    | cons t ts ih => simp [sizeItems, Item.size, sizeAll] at *; omega

theorem sizeItems_append (as bs : List Item) : sizeItems (as ++ bs) = sizeItems as + sizeItems bs := by
  induction as with
  | nil => simp [sizeItems]
  | cons a as ih => simp [sizeItems, ih]; omega

/-- The walk: `pol s t` opens the old front `s` when both fronts are
different subtrees, else the new front `t`. Every step consumes at least
one unit of `sizeItems`, so `fuel` at least the two sides' sizes never runs
out (`diff_exact`); production's loop is the same walk without the bound. -/
def diff (pol : Tree → Tree → Bool) : Nat → List Item → List Item → List Change
  | 0, _, _ => []
  | _ + 1, [], [] => []
  | fuel + 1, .entry x :: xs, .entry y :: ys =>
    if x.key < y.key then removed x :: diff pol fuel xs (.entry y :: ys)
    else if y.key < x.key then inserted y :: diff pol fuel (.entry x :: xs) ys
    else matched x y ++ diff pol fuel xs ys
  | fuel + 1, .sub s :: xs, .sub t :: ys =>
    if s.id = t.id then diff pol fuel xs ys
    else if pol s t then diff pol fuel (expand s ++ xs) (.sub t :: ys)
    else diff pol fuel (.sub s :: xs) (expand t ++ ys)
  | fuel + 1, .entry x :: xs, .sub t :: ys =>
    if x.key < first t then removed x :: diff pol fuel xs (.sub t :: ys)
    else diff pol fuel (.entry x :: xs) (expand t ++ ys)
  | fuel + 1, .sub s :: xs, .entry y :: ys =>
    if y.key < first s then inserted y :: diff pol fuel (.sub s :: xs) ys
    else diff pol fuel (expand s ++ xs) (.entry y :: ys)
  | fuel + 1, .sub s :: xs, [] => diff pol fuel (expand s ++ xs) []
  | fuel + 1, [], .sub t :: ys => diff pol fuel [] (expand t ++ ys)
  | fuel + 1, .entry x :: xs, [] => removed x :: diff pol fuel xs []
  | fuel + 1, [], .entry y :: ys => inserted y :: diff pol fuel [] ys

/-! Flattening. -/

theorem flatItems_append (as bs : List Item) :
    flatItems (as ++ bs) = flatItems as ++ flatItems bs := by
  induction as with
  | nil => simp [flatItems]
  | cons a as ih => simp [flatItems, ih]

theorem flatItems_expand (t : Tree) : flatItems (expand t) = t.flat := by
  cases t with
  | leaf i es =>
    simp only [expand, Tree.flat]
    induction es with
    | nil => rfl
    | cons e es ih => simp [flatItems, Item.flat, ih]
  | node i cs =>
    simp only [expand, Tree.flat]
    induction cs with
    | nil => rfl
    | cons t ts ih => simp [flatItems, Item.flat, flatAll, ih]

def ItemsAddressed (c : Nat → List Entry) (is : List Item) : Prop :=
  ∀ i ∈ is, ItemAddressed c i

theorem allAddressed_mem {c : Nat → List Entry} :
    ∀ {cs : List Tree}, AllAddressed c cs → ∀ t ∈ cs, Addressed c t
  | [], _, _, mem => by simp at mem
  | t :: ts, h, u, mem => by
    simp only [AllAddressed] at h
    rcases List.mem_cons.mp mem with rfl | mem
    · exact h.1
    · exact allAddressed_mem h.2 u mem

theorem expand_addressed {c : Nat → List Entry} {t : Tree} (h : Addressed c t) :
    ItemsAddressed c (expand t) := by
  cases t with
  | leaf i es =>
    intro item mem
    simp only [expand, List.mem_map] at mem
    obtain ⟨e, _, rfl⟩ := mem
    trivial
  | node i cs =>
    intro item mem
    simp only [expand, List.mem_map] at mem
    obtain ⟨u, umem, rfl⟩ := mem
    simp only [Addressed] at h
    exact allAddressed_mem h.2 u umem

theorem items_append {c : Nat → List Entry} {as bs : List Item}
    (ha : ItemsAddressed c as) (hb : ItemsAddressed c bs) : ItemsAddressed c (as ++ bs) := by
  intro i mem
  rcases List.mem_append.mp mem with mem | mem
  · exact ha i mem
  · exact hb i mem

theorem items_tail {c : Nat → List Entry} {i : Item} {is : List Item}
    (h : ItemsAddressed c (i :: is)) : ItemsAddressed c is :=
  fun j mem => h j (List.mem_cons_of_mem _ mem)

theorem item_size_pos (i : Item) : 0 < i.size := by
  cases i with
  | entry e => simp [Item.size]
  | sub t => cases t <;> simp [Item.size, Tree.size]

/-! The merge join forgets a shared prefix. -/

theorem mapDiff_prefix (p xs ys : List Entry) : mapDiff (p ++ xs) (p ++ ys) = mapDiff xs ys := by
  induction p with
  | nil => rfl
  | cons e p ih =>
    simp only [List.cons_append]
    rw [mapDiff]
    simp [matched, ih]

theorem mapDiff_nil_left (ys : List Entry) : mapDiff [] ys = ys.map inserted := by
  cases ys <;> rw [mapDiff]

/-- **Structural exactness.** With fuel at least the two sides' sizes, the
walk reports exactly the merge-join diff of the entries the two sides hold,
whichever differing subtree `pol` opens. -/
theorem diff_exact (c : Nat → List Entry) (pol : Tree → Tree → Bool) :
    ∀ (fuel : Nat) (as bs : List Item), ItemsAddressed c as → ItemsAddressed c bs →
      sizeItems as + sizeItems bs ≤ fuel →
      diff pol fuel as bs = mapDiff (flatItems as) (flatItems bs) := by
  intro fuel
  induction fuel with
  | zero =>
    intro as bs _ _ size
    cases as with
    | cons a _ => have := item_size_pos a; simp [sizeItems] at size; omega
    | nil =>
      cases bs with
      | cons b _ => have := item_size_pos b; simp [sizeItems] at size; omega
      | nil => simp [diff, flatItems, mapDiff_nil_left]
  | succ fuel ih =>
    intro as bs ha hb size
    match as, bs with
    | [], [] => simp [diff, flatItems, mapDiff_nil_left]
    | .entry x :: xs, .entry y :: ys =>
      have hxs := items_tail ha
      have hys := items_tail hb
      simp only [sizeItems, Item.size] at size
      simp only [diff, flatItems, Item.flat, List.singleton_append]
      rw [mapDiff]
      split
      · rw [ih xs (.entry y :: ys) hxs hb (by simp [sizeItems, Item.size]; omega)]
        simp [flatItems, Item.flat]
      · split
        · rw [ih (.entry x :: xs) ys ha hys (by simp [sizeItems, Item.size]; omega)]
          simp [flatItems, Item.flat]
        · rw [ih xs ys hxs hys (by omega)]
    | .sub s :: xs, .sub t :: ys =>
      have hs : Addressed c s := ha (.sub s) (by simp)
      have ht : Addressed c t := hb (.sub t) (by simp)
      have hxs := items_tail ha
      have hys := items_tail hb
      have ss := size_expand s
      have st := size_expand t
      have ps : 0 < sizeItems xs + 1 := by omega
      simp only [sizeItems, Item.size] at size
      simp only [diff, flatItems, Item.flat]
      split
      · rename_i same
        have flat_eq : s.flat = t.flat := by
          rw [← addressed_flat hs, ← addressed_flat ht, same]
        rw [ih xs ys hxs hys (by omega), flat_eq, mapDiff_prefix]
      · split
        · rw [ih (expand s ++ xs) (.sub t :: ys) (items_append (expand_addressed hs) hxs) hb
            (by simp [sizeItems, sizeItems_append, Item.size]; omega)]
          simp [flatItems_append, flatItems_expand, flatItems, Item.flat]
        · rw [ih (.sub s :: xs) (expand t ++ ys) ha (items_append (expand_addressed ht) hys)
            (by simp [sizeItems, sizeItems_append, Item.size]; omega)]
          simp [flatItems_append, flatItems_expand, flatItems, Item.flat]
    | .entry x :: xs, .sub t :: ys =>
      have ht : Addressed c t := hb (.sub t) (by simp)
      have hxs := items_tail ha
      have hys := items_tail hb
      have st := size_expand t
      simp only [sizeItems, Item.size] at size
      simp only [diff, flatItems, Item.flat, List.singleton_append]
      split
      · rename_i before
        rw [ih xs (.sub t :: ys) hxs hb (by simp [sizeItems, Item.size]; omega)]
        simp only [flatItems, Item.flat]
        unfold first at before
        cases hflat : t.flat with
        | nil => simp [hflat] at before
        | cons e es =>
          simp only [hflat] at before
          simp only [List.cons_append]
          rw [mapDiff]; simp [before]
      · rw [ih (.entry x :: xs) (expand t ++ ys) ha (items_append (expand_addressed ht) hys)
          (by simp [sizeItems, sizeItems_append, Item.size]; omega)]
        simp [flatItems_append, flatItems_expand, flatItems, Item.flat]
    | .sub s :: xs, .entry y :: ys =>
      have hs : Addressed c s := ha (.sub s) (by simp)
      have hxs := items_tail ha
      have hys := items_tail hb
      have ss := size_expand s
      simp only [sizeItems, Item.size] at size
      simp only [diff, flatItems, Item.flat, List.singleton_append]
      split
      · rename_i before
        rw [ih (.sub s :: xs) ys ha hys (by simp [sizeItems, Item.size]; omega)]
        simp only [flatItems, Item.flat]
        unfold first at before
        cases hflat : s.flat with
        | nil => simp [hflat] at before
        | cons e es =>
          simp only [hflat] at before
          simp only [List.cons_append]
          rw [mapDiff]; simp [before, Nat.not_lt.mpr (Nat.le_of_lt before)]
      · rw [ih (expand s ++ xs) (.entry y :: ys) (items_append (expand_addressed hs) hxs) hb
          (by simp [sizeItems, sizeItems_append, Item.size]; omega)]
        simp [flatItems_append, flatItems_expand, flatItems, Item.flat]
    | .sub s :: xs, [] =>
      have hs : Addressed c s := ha (.sub s) (by simp)
      have hxs := items_tail ha
      have ss := size_expand s
      simp only [sizeItems, Item.size] at size
      simp only [diff]
      rw [ih (expand s ++ xs) [] (items_append (expand_addressed hs) hxs) hb
        (by simp [sizeItems, sizeItems_append]; omega)]
      simp [flatItems_append, flatItems_expand, flatItems, Item.flat]
    | [], .sub t :: ys =>
      have ht : Addressed c t := hb (.sub t) (by simp)
      have hys := items_tail hb
      have st := size_expand t
      simp only [sizeItems, Item.size] at size
      simp only [diff]
      rw [ih [] (expand t ++ ys) ha (items_append (expand_addressed ht) hys)
        (by simp [sizeItems, sizeItems_append]; omega)]
      simp [flatItems_append, flatItems_expand, flatItems, Item.flat]
    | .entry x :: xs, [] =>
      have hxs := items_tail ha
      simp only [sizeItems, Item.size] at size
      simp only [diff]
      rw [ih xs [] hxs hb (by simp [sizeItems]; omega)]
      simp only [flatItems, Item.flat, List.singleton_append]
      rw [mapDiff]
    | [], .entry y :: ys =>
      have hys := items_tail hb
      simp only [sizeItems, Item.size] at size
      simp only [diff]
      rw [ih [] ys ha hys (by simp [sizeItems]; omega)]
      simp [flatItems, Item.flat, mapDiff_nil_left]

/-! On strictly ascending entries the merge join is the map diff. -/

def lookup (k : Nat) : List Entry → Option Nat
  | [] => none
  | e :: es => if e.key = k then some e.val else lookup k es

/-- Strictly ascending keys, what a leaf or a whole tree holds. -/
def Asc (es : List Entry) : Prop := es.Pairwise (fun a b => a.key < b.key)

theorem lookup_none {k : Nat} : ∀ {es : List Entry}, (∀ e ∈ es, e.key ≠ k) → lookup k es = none
  | [], _ => rfl
  | e :: es, h => by
    have he := h e (by simp)
    simp only [lookup, he, ite_false]
    exact lookup_none (fun u mem => h u (List.mem_cons_of_mem _ mem))

theorem lookup_some {k v : Nat} : ∀ {es : List Entry}, lookup k es = some v →
    ∃ e ∈ es, e.key = k ∧ e.val = v
  | [], h => by simp [lookup] at h
  | e :: es, h => by
    simp only [lookup] at h
    split at h
    · exact ⟨e, by simp, by assumption, by simpa using h⟩
    · obtain ⟨u, mem, hk, hv⟩ := lookup_some h
      exact ⟨u, List.mem_cons_of_mem _ mem, hk, hv⟩

theorem lookup_mem : ∀ {es : List Entry}, Asc es → ∀ e ∈ es, lookup e.key es = some e.val
  | [], _, _, mem => by simp at mem
  | x :: xs, asc, e, mem => by
    have ⟨below, rest⟩ := List.pairwise_cons.mp asc
    rcases List.mem_cons.mp mem with rfl | mem
    · simp [lookup]
    · have lt := below e mem
      have ne : x.key ≠ e.key := by omega
      simp only [lookup, ne, ite_false]
      exact lookup_mem rest e mem

theorem lookup_below {k : Nat} {x : Entry} {xs : List Entry} (asc : Asc (x :: xs))
    (le : k ≤ x.key) : lookup k xs = none := by
  have below := (List.pairwise_cons.mp asc).1
  exact lookup_none (fun e mem => by have := below e mem; omega)

theorem lookup_cons_lt {k : Nat} {x : Entry} {xs : List Entry} (asc : Asc (x :: xs))
    (lt : k < x.key) : lookup k (x :: xs) = none := by
  have : x.key ≠ k := by omega
  simp only [lookup, this, ite_false]
  exact lookup_below asc (Nat.le_of_lt lt)

theorem mapDiff_nil_right : ∀ xs : List Entry, mapDiff xs [] = xs.map removed
  | [] => by rw [mapDiff_nil_left]; rfl
  | x :: xs => by rw [mapDiff, mapDiff_nil_right xs]; rfl

theorem change_eq {ch : Change} {k : Nat} {o n : Option Nat}
    (hk : ch.key = k) (ho : ch.old = o) (hn : ch.new = n) : ch = ⟨k, o, n⟩ := by
  cases ch; simp_all

/-- One side holds no entries: every entry of the other is a change. -/
theorem one_sided {mk : Entry → Change} {side : Change → Option Nat} {other : Change → Option Nat}
    (hk : ∀ e, (mk e).key = e.key) (hs : ∀ e, side (mk e) = some e.val) (ho : ∀ e, other (mk e) = none)
    (back : ∀ ch : Change, other ch = none → ∀ e : Entry, e.key = ch.key → side ch = some e.val → mk e = ch)
    {es : List Entry} (asc : Asc es) (ch : Change) :
    ch ∈ es.map mk ↔ (other ch = none ∧ lookup ch.key es = side ch ∧ other ch ≠ side ch) := by
  constructor
  · intro mem
    obtain ⟨e, emem, rfl⟩ := List.mem_map.mp mem
    refine ⟨ho e, ?_, ?_⟩
    · rw [hk, hs, lookup_mem asc e emem]
    · rw [ho, hs]; simp
  · intro ⟨none_other, found, ne⟩
    cases hside : side ch with
    | none => rw [none_other, hside] at ne; exact absurd rfl ne
    | some v =>
      rw [hside] at found
      obtain ⟨e, emem, ek, ev⟩ := lookup_some found
      exact List.mem_map.mpr ⟨e, emem, back ch none_other e ek (by rw [hside, ev])⟩

/-- **Map diff.** On strictly ascending entries, the merge join reports a
change exactly for each key whose value differs, with both values. -/
theorem mapDiff_spec : ∀ (xs ys : List Entry), Asc xs → Asc ys → ∀ ch : Change,
    ch ∈ mapDiff xs ys ↔
      (lookup ch.key xs = ch.old ∧ lookup ch.key ys = ch.new ∧ ch.old ≠ ch.new)
  | [], ys, _, hy, ch => by
    rw [mapDiff_nil_left]
    have := one_sided (mk := inserted) (side := Change.new) (other := Change.old)
      (fun _ => rfl) (fun _ => rfl) (fun _ => rfl)
      (fun ch ho e hk hn => by cases ch; simp_all [inserted]) hy ch
    rw [this]
    simp only [lookup]
    constructor
    · intro ⟨h1, h2, h3⟩; exact ⟨h1.symm, h2, h3⟩
    · intro ⟨h1, h2, h3⟩; exact ⟨h1.symm, h2, h3⟩
  | x :: xs, [], hx, _, ch => by
    rw [mapDiff_nil_right]
    have := one_sided (mk := removed) (side := Change.old) (other := Change.new)
      (fun _ => rfl) (fun _ => rfl) (fun _ => rfl)
      (fun ch hn e hk ho => by cases ch; simp_all [removed]) hx ch
    rw [this]
    simp only [lookup]
    constructor
    · intro ⟨h1, h2, h3⟩; exact ⟨h2, h1.symm, fun eq => h3 eq.symm⟩
    · intro ⟨h1, h2, h3⟩; exact ⟨h2.symm, h1, fun eq => h3 eq.symm⟩
  | x :: xs, y :: ys, hx, hy, ch => by
    have rx := (List.pairwise_cons.mp hx).2
    have ry := (List.pairwise_cons.mp hy).2
    have hit : ∀ (e : Entry) (es : List Entry), e.key = ch.key →
        lookup ch.key (e :: es) = some e.val := fun e es h => by simp [lookup, h]
    have miss : ∀ (e : Entry) (es : List Entry), e.key ≠ ch.key →
        lookup ch.key (e :: es) = lookup ch.key es := fun e es h => by simp [lookup, h]
    rw [mapDiff]
    split
    · rename_i lt
      have ih := mapDiff_spec xs (y :: ys) rx hy ch
      rw [List.mem_cons, ih]
      by_cases hk : x.key = ch.key
      · rw [hit x xs hk, lookup_cons_lt hy (by omega), lookup_below hx (by omega)]
        constructor
        · rintro (rfl | ⟨h1, h2, h3⟩)
          · simp [removed]
          · exact absurd (h1.symm.trans h2) h3
        · intro ⟨h1, h2, _⟩
          exact Or.inl (change_eq hk.symm h1.symm h2.symm)
      · have ne : ch ≠ removed x := by intro eq; rw [eq] at hk; exact hk rfl
        rw [miss x xs hk]
        simp only [ne, false_or]
    · split
      · rename_i nlt lt
        have ih := mapDiff_spec (x :: xs) ys hx ry ch
        rw [List.mem_cons, ih]
        by_cases hk : y.key = ch.key
        · rw [hit y ys hk, lookup_cons_lt hx (by omega), lookup_below hy (by omega)]
          constructor
          · rintro (rfl | ⟨h1, h2, h3⟩)
            · simp [inserted]
            · exact absurd (h1.symm.trans h2) h3
          · intro ⟨h1, h2, _⟩
            exact Or.inl (change_eq hk.symm h1.symm h2.symm)
        · have ne : ch ≠ inserted y := by intro eq; rw [eq] at hk; exact hk rfl
          rw [miss y ys hk]
          simp only [ne, false_or]
      · rename_i nlt ngt
        have same : x.key = y.key := by omega
        have ih := mapDiff_spec xs ys rx ry ch
        rw [List.mem_append, ih]
        by_cases hk : x.key = ch.key
        · have hk' : y.key = ch.key := by omega
          rw [hit x xs hk, hit y ys hk', lookup_below hx (by omega), lookup_below hy (by omega)]
          by_cases hv : x.val = y.val
          · simp only [matched, hv]
            constructor
            · rintro (h | ⟨h1, h2, h3⟩)
              · simp at h
              · exact absurd (h1.symm.trans h2) h3
            · intro ⟨h1, h2, h3⟩
              exact absurd (h1.symm.trans h2) h3
          · simp only [matched, hv, ite_false]
            constructor
            · rintro (h | ⟨h1, h2, h3⟩)
              · rw [List.mem_singleton] at h
                rw [h]
                exact ⟨rfl, rfl, by simpa using hv⟩
              · exact absurd (h1.symm.trans h2) h3
            · intro ⟨h1, h2, _⟩
              exact Or.inl (List.mem_singleton.mpr (change_eq hk.symm h1.symm h2.symm))
        · have hk' : y.key ≠ ch.key := by omega
          have nm : ch ∉ matched x y := by
            unfold matched
            split
            · simp
            · rw [List.mem_singleton]; intro eq; rw [eq] at hk; exact hk rfl
          rw [miss x xs hk, miss y ys hk']
          simp only [nm, false_or]
termination_by xs ys => xs.length + ys.length

/-- **The structural diff is the map diff.** Diffing two whole trees
reports a change exactly for each key whose value differs between them,
with both values. -/
theorem diff_is_map_diff (c : Nat → List Entry) (pol : Tree → Tree → Bool)
    (before after : Tree) (hb : Addressed c before) (ha : Addressed c after)
    (sb : Asc before.flat) (sa : Asc after.flat) (fuel : Nat)
    (enough : before.size + after.size ≤ fuel) (ch : Change) :
    ch ∈ diff pol fuel [.sub before] [.sub after] ↔
      (lookup ch.key before.flat = ch.old ∧ lookup ch.key after.flat = ch.new ∧ ch.old ≠ ch.new) := by
  have hb' : ItemsAddressed c [.sub before] := fun i mem => by
    simp only [List.mem_singleton] at mem; subst mem; exact hb
  have ha' : ItemsAddressed c [.sub after] := fun i mem => by
    simp only [List.mem_singleton] at mem; subst mem; exact ha
  rw [diff_exact c pol fuel _ _ hb' ha' (by simpa [sizeItems, Item.size] using enough)]
  simpa [flatItems, Item.flat] using mapDiff_spec before.flat after.flat sb sa ch

/-! The conformance vector. The base tree holds keys 0..31, each valued
by itself, in four leaves of eight under one root. An edit copies the
root and the one leaf it touches (path copying, as `edit_batch` does) and
shares the other three, so the walk skips them by identity. -/

def run8 (start : Nat) : List Entry := (List.range 8).map fun i => ⟨start + i, start + i⟩

def base : Tree :=
  .node 0 ((List.range 4).map fun i => .leaf (i + 1) (run8 (8 * i)))

/-- A leaf with `key` put at `val` (kept in key order) or removed. -/
def editLeaf (op key val : Nat) (es : List Entry) : List Entry :=
  let kept := es.filter (·.key != key)
  if op = 0 then
    kept.filter (·.key < key) ++ ⟨key, val⟩ :: kept.filter (key < ·.key)
  else kept

/-- The base with one edit, copying only the root and the leaf covering
`key` (the last leaf covers every key past it). -/
def edited (op key val : Nat) : Tree :=
  .node 9 ((List.range 4).map fun i =>
    if i = min (key / 8) 3 then .leaf (10 + i) (editLeaf op key val (run8 (8 * i)))
    else .leaf (i + 1) (run8 (8 * i)))

/-- Production opens the subtree starting first; on a tie, the larger. -/
def opensOld (s t : Tree) : Bool :=
  first s < first t || (first s == first t && t.flat.length ≤ s.flat.length)

def decodeOpt : Nat → Option Nat
  | 0 => none
  | v + 1 => some v

/-- One row: `[op (0 put, 1 remove), key, value, changes (0 or 1),
change key, old (0 none, v + 1 some v), new (likewise)]`. -/
def diffRow (row : List Nat) : Bool :=
  match row with
  | [op, key, val, count, dkey, dold, dnew] =>
    let walked := diff opensOld 200 [.sub base] [.sub (edited op key val)]
    walked == (if count = 0 then [] else [⟨dkey, decodeOpt dold, decodeOpt dnew⟩])
  | _ => false

def rowsWithin (width : Nat) : Nat → List Nat → List (List Nat)
  | 0, _ => []
  | fuel + 1, flat =>
    if flat.isEmpty then [] else flat.take width :: rowsWithin width fuel (flat.drop width)

def rows (width : Nat) (flat : List Nat) : List (List Nat) :=
  rowsWithin width flat.length flat

def diffVector : Array Nat :=
  #[0, 5, 5, 0, 0, 0, 0,
    0, 5, 50, 1, 5, 6, 51,
    1, 12, 0, 1, 12, 13, 0,
    0, 40, 7, 1, 40, 0, 8,
    1, 33, 0, 0, 0, 0, 0,
    0, 31, 0, 1, 31, 32, 1,
    1, 0, 0, 1, 0, 1, 0,
    0, 20, 20, 0, 0, 0, 0]

theorem diff_vector_conforms : (rows 7 diffVector.toList).all diffRow = true := by decide

end TreeDiff
