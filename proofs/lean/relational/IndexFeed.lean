/-
Secondary indexes kept by feeding each commit's changes, for an index keyed
by whatever a row's fields yield: one value, a box, an interval, many keys.

A commit reports the rows it wrote, each with its old and new image. An
entity moved to another cluster is two of those rows, one gone and one new.
An entity whose scope changed inside its cluster wrote only its directory
row, so its other rows are added to the list. The feed retires gone rows
first, then installs the rest, and edits each index in one batch.

* `the_change_list_is_exact`: that list names every row that differs, once,
  with both images, and every row whose scope moved.
* `feed_reaches_the_commit`: fed retired-first, each change meets the row its
  entity has at that moment, and the last one leaves the committed rows.
* `a_commit_keeps_the_index`, `every_history_keeps_the_index`: an index so
  fed holds exactly the entries a fresh indexing of the head would post.
* `a_probe_is_a_scan`: so a probe's candidates are the rows a scan picks,
  none missing and none stale.

`installing_first_loses_a_rekeyed_row` shows the order is needed.
-/

/- Assumptions & Code-Path Map
System guarantee: after any history of commits an index answers for exactly
the rows of the head (`every_history_keeps_the_index`, `a_probe_is_a_scan`).

Assumptions:
  A1 `PTree::edit_batch` (crates/worth-ptree/src/edit.rs) applies its edits in
     order, the last one per key winning, and a range visit returns the
     entries in range. `Tree` is the list of those entries.
  A2 A head holds one row per entity and aspect: `OneRow`. A row lies in the
     cluster its entity's one directory row names
     (crates/worth-relational/src/rows/graph.rs).
  A3 The changes a commit hands the feed are the keys whose cells differ, with
     both images: crates/worth-relational/src/rows/candidate.rs.
  A4 What a row yields depends on its fields alone, each key once:
     `IndexSet::row_keys` (crates/worth-relational/src/indexes/mod.rs).
  Reachability: `feed_vector_conforms` (IndexVectors.lean) runs inserts,
  updates, deletes, scope moves inside a cluster and across clusters.

Modeled Rust paths: crates/worth-relational/src/commit/feed.rs (`feed_indexes`,
  `scope_of`), crates/worth-relational/src/rows/graph.rs (`scope_updates`),
  crates/worth-relational/src/indexes/ordered.rs (`OrderedIndex::update`),
  crates/worth-relational/src/indexes/spatial.rs,
  crates/worth-relational/src/indexes/interval.rs and
  crates/worth-relational/src/indexes/multikey.rs (the same edit per key).

Unmodeled Rust paths: how a spatial or interval tree finds the entries that
  meet a probe (crates/worth-ptree/src/spatial.rs,
  crates/worth-ptree/src/interval.rs); skipping a row whose key stands still,
  which leaves the same entries; grouped sums (GroupSum.lean) and the dense
  arena; indexes over bundled rows, which follow the owner's row; a probe's
  disclosure, which is
  proofs/lean/composition/indexed_disclosure/IndexedDisclosureEquivalence.lean.

Rust witnesses:
  crates/worth-home/tests/suite/index_vectors.rs::indexes_and_rankings_follow_each_commit_as_the_lean_model_records
-/

namespace IndexFeed

/-! ## A persistent tree, as the entries it holds -/

abbrev Tree (κ ν : Type) := List (κ × ν)

inductive Edit (κ ν : Type) where
  | put (key : κ) (value : ν)
  | remove (key : κ)

/-- Entries told apart by `name` are equal once their names are. -/
theorem same_name {α β : Type} {name : α → β} {xs : List α}
    (apart : xs.Pairwise fun a b => name a ≠ name b) {a b : α} (ha : a ∈ xs) (hb : b ∈ xs)
    (same : name a = name b) : a = b := by
  induction xs with
  | nil => cases ha
  | cons head rest ih =>
    have ⟨first, others⟩ := List.pairwise_cons.1 apart
    rcases List.mem_cons.1 ha with isA | inA <;> rcases List.mem_cons.1 hb with isB | inB
    · rw [isA, isB]
    · exact absurd (isA ▸ same) (first b inB)
    · exact absurd (isB ▸ same).symm (first a inA)
    · exact ih others inA inB

section Trees
variable {κ ν : Type} [DecidableEq κ]

def without (k : κ) (t : Tree κ ν) : Tree κ ν := t.filter fun entry => decide (entry.1 ≠ k)

def apply (t : Tree κ ν) : Edit κ ν → Tree κ ν
  | .put k v => (k, v) :: without k t
  | .remove k => without k t

/-- `PTree::edit_batch`: the edits in order, the last one per key winning. -/
def editBatch (t : Tree κ ν) (edits : List (Edit κ ν)) : Tree κ ν := edits.foldl apply t

/-- One value per key. -/
def Keyed (t : Tree κ ν) : Prop := t.Pairwise fun a b => a.1 ≠ b.1

def get (t : Tree κ ν) (k : κ) : Option ν :=
  (t.find? fun entry => decide (entry.1 = k)).map Prod.snd

theorem mem_without {k : κ} {t : Tree κ ν} {entry : κ × ν} :
    entry ∈ without k t ↔ entry ∈ t ∧ entry.1 ≠ k := by simp [without]

theorem keyed_apply {t : Tree κ ν} (h : Keyed t) (edit : Edit κ ν) : Keyed (apply t edit) := by
  cases edit with
  | remove k => exact List.Pairwise.filter _ h
  | put k v =>
    refine List.pairwise_cons.2 ⟨?_, List.Pairwise.filter _ h⟩
    intro entry held
    exact fun same => (mem_without.1 held).2 same.symm

theorem keyed_editBatch {t : Tree κ ν} (h : Keyed t) (edits : List (Edit κ ν)) :
    Keyed (editBatch t edits) := by
  induction edits generalizing t with
  | nil => exact h
  | cons edit _ ih => exact ih (keyed_apply h edit)

omit [DecidableEq κ] in
theorem keyed_unique {t : Tree κ ν} (h : Keyed t) {k : κ} {v w : ν}
    (hv : (k, v) ∈ t) (hw : (k, w) ∈ t) : v = w :=
  congrArg Prod.snd (same_name (name := Prod.fst) h hv hw rfl)

theorem get_eq_some {t : Tree κ ν} (h : Keyed t) {k : κ} {v : ν} :
    get t k = some v ↔ (k, v) ∈ t := by
  constructor
  · intro found
    simp only [get, Option.map_eq_some_iff] at found
    obtain ⟨⟨k', v'⟩, at_, rfl⟩ := found
    have same : k' = k := by simpa using List.find?_some at_
    exact same ▸ List.mem_of_find?_eq_some at_
  · intro held
    cases found : t.find? fun entry => decide (entry.1 = k) with
    | none => exact absurd (List.find?_eq_none.1 found _ held) (by simp)
    | some entry =>
      obtain ⟨k', v'⟩ := entry
      have same : k' = k := by simpa using List.find?_some found
      subst same
      simp [get, found, keyed_unique h (List.mem_of_find?_eq_some found) held]

theorem get_eq_none {t : Tree κ ν} {k : κ} : get t k = none ↔ ∀ v, (k, v) ∉ t := by
  simp only [get, Option.map_eq_none_iff, List.find?_eq_none, decide_eq_true_eq]
  constructor
  · intro missing v held
    exact missing _ held rfl
  · rintro missing ⟨k', v⟩ held rfl
    exact missing v held

/-- Two trees of one entry set are the same entries in some order. -/
theorem perm_of_entries {α : Type} {xs ys : List α} (hx : xs.Nodup) (hy : ys.Nodup)
    (same : ∀ a, a ∈ xs ↔ a ∈ ys) : xs.Perm ys :=
  (List.perm_ext_iff_of_nodup hx hy).2 same

omit [DecidableEq κ] in
theorem keyed_nodup {t : Tree κ ν} (h : Keyed t) : t.Nodup :=
  List.Pairwise.imp (fun apart same => apart (congrArg Prod.fst same)) h

end Trees

/-! ## Committed rows and the changes a commit reports -/

/-- One entity's row of the indexed aspect. `cluster` is the physical
partition its key starts with, `scope` the disclosure scope its directory
row names. -/
structure Row (φ : Type) where
  entity : Nat
  cluster : Nat
  scope : Nat
  fields : φ
  deriving DecidableEq

abbrev Image (φ : Type) := List (Row φ)

/-- An entity lives in one cluster, so it has one row of the aspect. -/
def OneRow {φ : Type} (rows : Image φ) : Prop := rows.Pairwise fun a b => a.entity ≠ b.entity

structure Change (φ : Type) where
  cluster : Nat
  entity : Nat
  before : Option φ
  after : Option φ
  deriving DecidableEq

section Commits
variable {φ : Type}

theorem one_row {rows : Image φ} (h : OneRow rows) {a b : Row φ} (ha : a ∈ rows) (hb : b ∈ rows)
    (same : a.entity = b.entity) : a = b :=
  same_name (name := Row.entity) h ha hb same

/-- The fields stored at a physical row key. -/
def cellAt (rows : Image φ) (cluster entity : Nat) : Option φ :=
  (rows.find? fun r => decide (r.cluster = cluster ∧ r.entity = entity)).map Row.fields

theorem cellAt_some {rows : Image φ} (h : OneRow rows) {c e : Nat} {f : φ} :
    cellAt rows c e = some f ↔ ∃ r ∈ rows, r.cluster = c ∧ r.entity = e ∧ r.fields = f := by
  simp only [cellAt, Option.map_eq_some_iff]
  constructor
  · rintro ⟨r, found, rfl⟩
    have keyed := List.find?_some found
    simp only [decide_eq_true_eq] at keyed
    exact ⟨r, List.mem_of_find?_eq_some found, keyed.1, keyed.2, rfl⟩
  · rintro ⟨r, held, rfl, rfl, rfl⟩
    cases found : rows.find? fun s => decide (s.cluster = r.cluster ∧ s.entity = r.entity) with
    | none => exact absurd (List.find?_eq_none.1 found _ held) (by simp)
    | some s =>
      have keyed := List.find?_some found
      simp only [decide_eq_true_eq] at keyed
      exact ⟨s, rfl, by rw [one_row h (List.mem_of_find?_eq_some found) held keyed.2]⟩

theorem cellAt_none {rows : Image φ} {c e : Nat} :
    cellAt rows c e = none ↔ ∀ r ∈ rows, ¬(r.cluster = c ∧ r.entity = e) := by
  simp [cellAt, List.find?_eq_none]

/-- `scope_of`: the directory row after the commit names the scope, or the
one before it when the entity is gone. -/
def scopeOf (old new : Image φ) (entity : Nat) : Nat :=
  match new.find? fun r => decide (r.entity = entity) with
  | some r => r.scope
  | none =>
    match old.find? fun r => decide (r.entity = entity) with
    | some r => r.scope
    | none => 0

theorem scopeOf_new {old new : Image φ} (h : OneRow new) {r : Row φ} (held : r ∈ new) :
    scopeOf old new r.entity = r.scope := by
  unfold scopeOf
  cases found : new.find? fun s => decide (s.entity = r.entity) with
  | none => exact absurd (List.find?_eq_none.1 found _ held) (by simp)
  | some s =>
    have same : s.entity = r.entity := by simpa using List.find?_some found
    simp [one_row h (List.mem_of_find?_eq_some found) held same]

/-- The rows a commit wrote: every physical key whose cell differs. -/
def written [DecidableEq φ] (old new : Image φ) : List (Change φ) :=
  (old.filterMap fun r =>
    if cellAt new r.cluster r.entity = some r.fields then none
    else some ⟨r.cluster, r.entity, some r.fields, cellAt new r.cluster r.entity⟩) ++
  new.filterMap fun r =>
    if cellAt old r.cluster r.entity = none then
      some ⟨r.cluster, r.entity, none, some r.fields⟩
    else none

/-- `scope_updates`: rows left unwritten whose entity changed scope inside
its cluster. -/
def rescoped [DecidableEq φ] (old new : Image φ) : List (Change φ) :=
  old.filterMap fun r =>
    if cellAt new r.cluster r.entity = some r.fields ∧ scopeOf old new r.entity ≠ r.scope then
      some ⟨r.cluster, r.entity, some r.fields, some r.fields⟩
    else none

/-- What a feed may rely on: every key once, with both its images; every
written key; and every row whose scope moved. -/
structure Exact (old new : Image φ) (changes : List (Change φ)) : Prop where
  once : changes.Pairwise fun a b => ¬(a.cluster = b.cluster ∧ a.entity = b.entity)
  images : ∀ c : Change φ, c ∈ changes →
    c.before = cellAt old c.cluster c.entity ∧ c.after = cellAt new c.cluster c.entity
  present : ∀ c : Change φ, c ∈ changes → c.before ≠ none ∨ c.after ≠ none
  writes : ∀ cluster entity : Nat, cellAt old cluster entity ≠ cellAt new cluster entity →
    ∃ c ∈ changes, c.cluster = cluster ∧ c.entity = entity
  moves : ∀ r ∈ old, ∀ n ∈ new, n.cluster = r.cluster → n.entity = r.entity →
    n.scope ≠ r.scope → ∃ c ∈ changes, c.cluster = r.cluster ∧ c.entity = r.entity

/-- Retire old keys before installing new ones. -/
def retiredFirst (changes : List (Change φ)) : List (Change φ) :=
  changes.filter (fun c => c.after.isNone) ++ changes.filter fun c => c.after.isSome

/-- The rows one fed change leaves. -/
def stepRow (scope : Nat → Nat) (rows : Image φ) (c : Change φ) : Image φ :=
  let others := rows.filter fun r => decide (r.entity ≠ c.entity)
  match c.after with
  | none => others
  | some fields => ⟨c.entity, c.cluster, scope c.entity, fields⟩ :: others

/-- The change's before image is the row the entity has now, if any. -/
def Ready (rows : Image φ) (c : Change φ) : Prop :=
  ∀ r ∈ rows, r.entity = c.entity → c.before = some r.fields

def Run (scope : Nat → Nat) : Image φ → List (Change φ) → Prop
  | _, [] => True
  | rows, c :: rest => Ready rows c ∧ Run scope (stepRow scope rows c) rest

theorem run_append {scope : Nat → Nat} {rows : Image φ} {xs ys : List (Change φ)}
    (hx : Run scope rows xs) (hy : Run scope (xs.foldl (stepRow scope) rows) ys) :
    Run scope rows (xs ++ ys) := by
  induction xs generalizing rows with
  | nil => exact hy
  | cons c _ ih => exact ⟨hx.1, ih hx.2 hy⟩

theorem oneRow_step {scope : Nat → Nat} {rows : Image φ} (h : OneRow rows) (c : Change φ) :
    OneRow (stepRow scope rows c) := by
  unfold stepRow
  cases c.after with
  | none => exact List.Pairwise.filter _ h
  | some f =>
    refine List.pairwise_cons.2 ⟨?_, List.Pairwise.filter _ h⟩
    intro r held
    simp only [List.mem_filter, decide_eq_true_eq] at held
    exact fun same => held.2 same.symm

theorem oneRow_steps {scope : Nat → Nat} {rows : Image φ} (h : OneRow rows)
    (cs : List (Change φ)) : OneRow (cs.foldl (stepRow scope) rows) := by
  induction cs generalizing rows with
  | nil => exact h
  | cons c _ ih => exact ih (oneRow_step h c)

theorem after_removals {scope : Nat → Nat} {rows : Image φ} {cs : List (Change φ)}
    (removals : ∀ c ∈ cs, c.after = none) {r : Row φ} :
    r ∈ cs.foldl (stepRow scope) rows ↔ r ∈ rows ∧ ∀ c ∈ cs, c.entity ≠ r.entity := by
  induction cs generalizing rows with
  | nil => simp
  | cons c rest ih =>
    have dead := removals c List.mem_cons_self
    simp only [List.foldl_cons, ih fun d hd => removals d (List.mem_cons_of_mem _ hd)]
    simp only [stepRow, dead, List.mem_filter, decide_eq_true_eq, List.forall_mem_cons]
    constructor
    · rintro ⟨⟨held, apart⟩, rest'⟩
      exact ⟨held, fun same => apart same.symm, rest'⟩
    · rintro ⟨held, apart, rest'⟩
      exact ⟨⟨held, fun same => apart same.symm⟩, rest'⟩

theorem after_distinct {scope : Nat → Nat} {rows : Image φ} {cs : List (Change φ)}
    (apart : cs.Pairwise fun a b => a.entity ≠ b.entity) {r : Row φ} :
    r ∈ cs.foldl (stepRow scope) rows ↔
      (r ∈ rows ∧ ∀ c ∈ cs, c.entity ≠ r.entity) ∨
        ∃ c ∈ cs, c.after = some r.fields ∧ r = ⟨c.entity, c.cluster, scope c.entity, r.fields⟩ := by
  induction cs generalizing rows with
  | nil => simp
  | cons c rest ih =>
    have ⟨first, rest'⟩ := List.pairwise_cons.1 apart
    simp only [List.foldl_cons, ih rest']
    have stepped : r ∈ stepRow scope rows c ↔ (r ∈ rows ∧ r.entity ≠ c.entity) ∨
        c.after = some r.fields ∧ r = ⟨c.entity, c.cluster, scope c.entity, r.fields⟩ := by
      unfold stepRow
      cases c.after with
      | none => simp
      | some f =>
        simp only [List.mem_cons, List.mem_filter, decide_eq_true_eq, Option.some.injEq]
        constructor
        · rintro (rfl | held)
          · exact .inr ⟨rfl, rfl⟩
          · exact .inl held
        · rintro (held | ⟨rfl, shape⟩)
          · exact .inr held
          · exact .inl shape
    rw [stepped]
    simp only [List.mem_cons, forall_eq_or_imp, exists_eq_or_imp]
    constructor
    · rintro (⟨⟨held, other⟩ | fresh, unlike⟩ | later)
      · exact .inl ⟨held, fun same => other same.symm, unlike⟩
      · exact .inr (.inl fresh)
      · exact .inr (.inr later)
    · rintro (⟨held, other, unlike⟩ | fresh | later)
      · exact .inl ⟨.inl ⟨held, fun same => other same.symm⟩, unlike⟩
      · refine .inl ⟨.inr fresh, fun d hd same => first d hd ?_⟩
        rw [fresh.2] at same; exact same.symm
      · exact .inr later

theorem run_removals {scope : Nat → Nat} {old rows : Image φ} (one : OneRow old)
    (sub : ∀ r ∈ rows, r ∈ old) {cs : List (Change φ)}
    (removals : ∀ c ∈ cs, c.after = none)
    (images : ∀ c ∈ cs, c.before = cellAt old c.cluster c.entity ∧ c.before ≠ none) :
    Run scope rows cs := by
  induction cs generalizing rows with
  | nil => trivial
  | cons c rest ih =>
    refine ⟨?_, ih (fun r held => ?_) (fun d hd => removals d (List.mem_cons_of_mem _ hd))
      fun d hd => images d (List.mem_cons_of_mem _ hd)⟩
    · intro r held same
      have ⟨stored, held'⟩ := images c List.mem_cons_self
      obtain ⟨f, before⟩ := Option.ne_none_iff_exists'.1 held'
      obtain ⟨s, hs, _, entity, rfl⟩ := (cellAt_some one).1 (stored ▸ before)
      rw [before, one_row one hs (sub r held) (entity.trans same.symm)]
    · simp only [stepRow, removals c List.mem_cons_self, List.mem_filter] at held
      exact sub r held.1

theorem run_installs {scope : Nat → Nat} {rows : Image φ} {cs : List (Change φ)}
    (apart : cs.Pairwise fun a b => a.entity ≠ b.entity)
    (ready : ∀ c ∈ cs, Ready rows c) : Run scope rows cs := by
  induction cs generalizing rows with
  | nil => trivial
  | cons c rest ih =>
    have ⟨first, rest'⟩ := List.pairwise_cons.1 apart
    refine ⟨ready c List.mem_cons_self, ih rest' fun d hd r held same => ?_⟩
    refine ready d (List.mem_cons_of_mem _ hd) r ?_ same
    unfold stepRow at held
    cases after : c.after with
    | none =>
      rw [after] at held
      exact (List.mem_filter.1 held).1
    | some f =>
      rw [after] at held
      rcases List.mem_cons.1 held with rfl | held
      · exact absurd same (first d hd)
      · exact (List.mem_filter.1 held).1

/-- Feeding an exact change list in the retired-first order meets each
entity's present row at every step, and ends at the committed rows. -/
theorem feed_reaches_the_commit {old new : Image φ} (oneOld : OneRow old) (oneNew : OneRow new)
    {changes : List (Change φ)} (exact_ : Exact old new changes) :
    Run (scopeOf old new) old (retiredFirst changes) ∧
      ((retiredFirst changes).foldl (stepRow (scopeOf old new)) old).Perm new := by
  let gone := changes.filter fun c => c.after.isNone
  let kept := changes.filter fun c => c.after.isSome
  have inGone : ∀ c : Change φ, c ∈ gone ↔ c ∈ changes ∧ c.after = none := by simp [gone]
  have inKept : ∀ c : Change φ, c ∈ kept ↔ c ∈ changes ∧ c.after ≠ none := by
    simp [kept, Option.isSome_iff_ne_none]
  -- The committed row behind an install, and behind a removal.
  have installed : ∀ c ∈ kept, ∃ n ∈ new, n.cluster = c.cluster ∧ n.entity = c.entity ∧
      c.after = some n.fields := by
    intro c held
    have ⟨listed, lives⟩ := (inKept c).1 held
    obtain ⟨f, after⟩ := Option.ne_none_iff_exists'.1 lives
    obtain ⟨n, hn, cl, en, rfl⟩ := (cellAt_some oneNew).1 ((exact_.images c listed).2 ▸ after)
    exact ⟨n, hn, cl, en, after⟩
  have removed : ∀ c ∈ gone, ∃ r ∈ old, r.cluster = c.cluster ∧ r.entity = c.entity := by
    intro c held
    have ⟨listed, dead⟩ := (inGone c).1 held
    have lived := (exact_.present c listed).resolve_right (fun h => h dead)
    obtain ⟨f, before⟩ := Option.ne_none_iff_exists'.1 lived
    obtain ⟨r, hr, cl, en, _⟩ := (cellAt_some oneOld).1 ((exact_.images c listed).1 ▸ before)
    exact ⟨r, hr, cl, en⟩
  have apart : kept.Pairwise fun a b => a.entity ≠ b.entity := by
    have once : kept.Pairwise fun a b => ¬(a.cluster = b.cluster ∧ a.entity = b.entity) :=
      List.Pairwise.filter _ exact_.once
    refine List.Pairwise.imp_of_mem ?_ once
    intro a b ha hb unlike same
    obtain ⟨m, hm, mc, me, _⟩ := installed a ha
    obtain ⟨n, hn, nc, ne, _⟩ := installed b hb
    have := one_row oneNew hm hn (by omega)
    subst this
    exact unlike ⟨mc.symm.trans nc, same⟩
  have rest : ∀ r : Row φ, r ∈ gone.foldl (stepRow (scopeOf old new)) old ↔
      r ∈ old ∧ ∀ c ∈ gone, c.entity ≠ r.entity := fun r =>
    after_removals fun c hc => ((inGone c).1 hc).2
  have ready : ∀ c ∈ kept, Ready (gone.foldl (stepRow (scopeOf old new)) old) c := by
    intro c held r hr same
    have ⟨inOld, untouched⟩ := (rest r).1 hr
    have listed := ((inKept c).1 held).1
    obtain ⟨n, hn, nc, ne, after⟩ := installed c held
    have stored : cellAt old r.cluster r.entity = some r.fields :=
      (cellAt_some oneOld).2 ⟨r, inOld, rfl, rfl, rfl⟩
    by_cases cluster : r.cluster = c.cluster
    · rw [(exact_.images c listed).1, ← cluster, ← same, stored]
    · have vacant : cellAt new r.cluster r.entity = none := by
        refine cellAt_none.2 fun m hm key => cluster ?_
        have := one_row oneNew hm hn (by omega)
        subst this
        omega
      obtain ⟨d, hd, dc, de⟩ := exact_.writes r.cluster r.entity (by simp [stored, vacant])
      have dead : d.after = none := by rw [(exact_.images d hd).2, dc, de, vacant]
      exact absurd de (untouched d ((inGone d).2 ⟨hd, dead⟩))
  have whole : retiredFirst changes = gone ++ kept := rfl
  constructor
  · rw [whole]
    refine run_append (run_removals oneOld (fun _ h => h) (fun c hc => ((inGone c).1 hc).2) ?_)
      (run_installs apart ready)
    intro c hc
    have ⟨listed, dead⟩ := (inGone c).1 hc
    exact ⟨(exact_.images c listed).1, (exact_.present c listed).resolve_right (fun h => h dead)⟩
  · have oneEnd := oneRow_steps (scope := scopeOf old new) oneOld (retiredFirst changes)
    have nodup : ∀ {rows : Image φ}, OneRow rows → rows.Nodup := fun h =>
      List.Pairwise.imp (fun unlike same => unlike (congrArg Row.entity same)) h
    refine perm_of_entries (nodup oneEnd) (nodup oneNew) fun r => ?_
    rw [whole, List.foldl_append,
      after_distinct apart, rest]
    have some_of : ∀ c : Change φ, c ∈ changes → c ∈ gone ∨ c ∈ kept := fun c hc => by
      rw [inGone, inKept]
      by_cases dead : c.after = none
      · exact .inl ⟨hc, dead⟩
      · exact .inr ⟨hc, dead⟩
    constructor
    · rintro (⟨⟨inOld, unretired⟩, unwritten⟩ | ⟨c, hc, after, shape⟩)
      · have untouched : ∀ c : Change φ, c ∈ changes → c.entity ≠ r.entity := fun c hc =>
          (some_of c hc).elim (unretired c) (unwritten c)
        have stored : cellAt old r.cluster r.entity = some r.fields :=
          (cellAt_some oneOld).2 ⟨r, inOld, rfl, rfl, rfl⟩
        by_cases same : cellAt old r.cluster r.entity = cellAt new r.cluster r.entity
        · obtain ⟨n, hn, nc, ne, nf⟩ := (cellAt_some oneNew).1 (same ▸ stored)
          by_cases scope : n.scope = r.scope
          · have : n = r := by
              cases n; cases r; simp_all
            exact this ▸ hn
          · obtain ⟨c, hc, _, ce⟩ := exact_.moves r inOld n hn nc ne scope
            exact absurd ce (untouched c hc)
        · obtain ⟨c, hc, _, ce⟩ := exact_.writes _ _ same
          exact absurd ce (untouched c hc)
      · obtain ⟨n, hn, nc, ne, nafter⟩ := installed c hc
        have fields : n.fields = r.fields := by simpa [after] using nafter.symm
        have scope := scopeOf_new (old := old) oneNew hn
        have : r = n := by
          rw [shape, ← ne, scope, ← nc, ← fields]
        exact this ▸ hn
    · intro hn
      by_cases listed : ∃ c ∈ changes, c.cluster = r.cluster ∧ c.entity = r.entity
      · obtain ⟨c, hc, cc, ce⟩ := listed
        have after : c.after = some r.fields := by
          rw [(exact_.images c hc).2, cc, ce]
          exact (cellAt_some oneNew).2 ⟨r, hn, rfl, rfl, rfl⟩
        refine .inr ⟨c, (inKept c).2 ⟨hc, by simp [after]⟩, after, ?_⟩
        rw [cc, ce, scopeOf_new oneNew hn]
      · have stored : cellAt new r.cluster r.entity = some r.fields :=
          (cellAt_some oneNew).2 ⟨r, hn, rfl, rfl, rfl⟩
        have same : cellAt old r.cluster r.entity = cellAt new r.cluster r.entity :=
          Classical.byContradiction fun unlike => listed (exact_.writes _ _ unlike)
        obtain ⟨o, ho, oc, oe, of_⟩ := (cellAt_some oneOld).1 (same.trans stored)
        have scope : r.scope = o.scope := Classical.byContradiction fun unlike =>
          listed (oc ▸ oe ▸ exact_.moves o ho r hn oc.symm oe.symm unlike)
        have : o = r := by cases o; cases r; simp_all
        subst this
        refine .inl ⟨⟨ho, fun c hc ce => ?_⟩, fun c hc ce => ?_⟩
        · obtain ⟨m, hm, mc, me⟩ := removed c hc
          have := one_row oneOld hm ho (me.trans ce)
          subst this
          exact listed ⟨c, ((inGone c).1 hc).1, mc.symm, me.symm⟩
        · obtain ⟨m, hm, mc, me, _⟩ := installed c hc
          have := one_row oneNew hm hn (me.trans ce)
          subst this
          exact listed ⟨c, ((inKept c).1 hc).1, mc.symm, me.symm⟩

/-- The changes a commit feeds: its written rows and the rows whose scope
moved under them. -/
def changesOf [DecidableEq φ] (old new : Image φ) : List (Change φ) :=
  written old new ++ rescoped old new

theorem the_change_list_is_exact [DecidableEq φ] {old new : Image φ} (oneOld : OneRow old)
    (oneNew : OneRow new) : Exact old new (changesOf old new) := by
  have at_ : ∀ {rows : Image φ}, OneRow rows → ∀ r ∈ rows,
      cellAt rows r.cluster r.entity = some r.fields := fun one r hr =>
    (cellAt_some one).2 ⟨r, hr, rfl, rfl, rfl⟩
  have shape : ∀ c : Change φ, c ∈ changesOf old new ↔
      (∃ r ∈ old, cellAt new r.cluster r.entity ≠ some r.fields ∧
        c = ⟨r.cluster, r.entity, some r.fields, cellAt new r.cluster r.entity⟩) ∨
      (∃ r ∈ new, cellAt old r.cluster r.entity = none ∧
        c = ⟨r.cluster, r.entity, none, some r.fields⟩) ∨
      ∃ r ∈ old, (cellAt new r.cluster r.entity = some r.fields ∧
        scopeOf old new r.entity ≠ r.scope) ∧
        c = ⟨r.cluster, r.entity, some r.fields, some r.fields⟩ := by
    intro c
    simp only [changesOf, written, rescoped, List.mem_append, List.mem_filterMap, or_assoc]
    refine or_congr ?_ (or_congr ?_ ?_) <;> refine exists_congr fun r => and_congr_right fun _ => ?_
    · split <;> simp_all [eq_comm]
    · split <;> simp_all [eq_comm]
    · split <;> simp_all [eq_comm]
  constructor
  · unfold changesOf written rescoped
    refine List.pairwise_append.2 ⟨List.pairwise_append.2 ⟨?_, ?_, ?_⟩, ?_, ?_⟩
    · refine List.Pairwise.filterMap _ ?_ oneOld
      intro a b unlike c hc d hd key
      split at hc <;> split at hd <;> simp at hc hd
      subst hc hd; exact unlike key.2
    · refine List.Pairwise.filterMap _ ?_ oneNew
      intro a b unlike c hc d hd key
      split at hc <;> split at hd <;> simp at hc hd
      subst hc hd; exact unlike key.2
    · intro c hc d hd key
      simp only [List.mem_filterMap] at hc hd
      obtain ⟨r, hr, hc⟩ := hc
      obtain ⟨n, _, hd⟩ := hd
      split at hc <;> split at hd <;> simp at hc hd
      rename_i vacant
      subst hc hd
      simp only at key
      rw [← key.1, ← key.2, at_ oneOld r hr] at vacant
      exact absurd vacant (by simp)
    · refine List.Pairwise.filterMap _ ?_ oneOld
      intro a b unlike c hc d hd key
      split at hc <;> split at hd <;> simp at hc hd
      subst hc hd; exact unlike key.2
    · intro c hc d hd key
      simp only [List.mem_append, List.mem_filterMap] at hc hd
      obtain ⟨n, hn, hd⟩ := hd
      split at hd <;> simp at hd
      rename_i moved
      subst hd
      rcases hc with ⟨r, hr, hc⟩ | ⟨r, hr, hc⟩
      · split at hc <;> simp at hc
        rename_i changed
        subst hc
        have := one_row oneOld hr hn key.2
        subst this
        exact changed moved.1
      · split at hc <;> simp at hc
        rename_i vacant
        subst hc
        simp only at key
        rw [key.1, key.2, at_ oneOld n hn] at vacant
        exact absurd vacant (by simp)
  · intro c hc
    rcases (shape c).1 hc with ⟨r, hr, _, rfl⟩ | ⟨r, hr, vacant, rfl⟩ | ⟨r, hr, held, rfl⟩
    · exact ⟨(at_ oneOld r hr).symm, rfl⟩
    · exact ⟨vacant.symm, (at_ oneNew r hr).symm⟩
    · exact ⟨(at_ oneOld r hr).symm, held.1.symm⟩
  · intro c hc
    rcases (shape c).1 hc with ⟨r, _, _, rfl⟩ | ⟨r, _, _, rfl⟩ | ⟨r, _, _, rfl⟩ <;> simp
  · intro cluster entity unlike
    cases stored : cellAt old cluster entity with
    | some f =>
      obtain ⟨r, hr, rfl, rfl, rfl⟩ := (cellAt_some oneOld).1 stored
      exact ⟨_, (shape _).2 (.inl ⟨r, hr, fun same => unlike (stored.trans same.symm), rfl⟩),
        rfl, rfl⟩
    | none =>
      obtain ⟨f, fresh⟩ := Option.ne_none_iff_exists'.1 fun same => unlike (stored.trans same.symm)
      obtain ⟨r, hr, rfl, rfl, rfl⟩ := (cellAt_some oneNew).1 fresh
      exact ⟨_, (shape _).2 (.inr (.inl ⟨r, hr, stored, rfl⟩)), rfl, rfl⟩
  · intro r hr n hn cl en scope
    by_cases same : cellAt new r.cluster r.entity = some r.fields
    · refine ⟨_, (shape _).2 (.inr (.inr ⟨r, hr, ⟨same, ?_⟩, rfl⟩)), rfl, rfl⟩
      rw [← en, scopeOf_new oneNew hn]; exact scope
    · exact ⟨_, (shape _).2 (.inl ⟨r, hr, same, rfl⟩), rfl, rfl⟩

/-! ## An index keyed by what each row's fields yield -/

variable {κ ν : Type} [DecidableEq κ]

/-- The edits one fed change makes to an index whose rows yield `entries`:
retire what the old fields yielded, then post what the new ones yield. -/
def indexEdits (entries : φ → Tree κ ν) (c : Change φ) : List (Edit (κ × Nat) ν) :=
  ((c.before.map entries).getD []).map (fun entry => .remove (entry.1, c.entity)) ++
    ((c.after.map entries).getD []).map fun entry => .put (entry.1, c.entity) entry.2

/-- `IndexSet::apply` for one index: one batch over the ordered feed. -/
def feedIndex (entries : φ → Tree κ ν) (t : Tree (κ × Nat) ν) (changes : List (Change φ)) :
    Tree (κ × Nat) ν :=
  editBatch t ((retiredFirst changes).flatMap (indexEdits entries))

/-- The index holds exactly what a scan of the rows would post. -/
structure IsIndexOf (entries : φ → Tree κ ν) (t : Tree (κ × Nat) ν) (rows : Image φ) : Prop where
  keyed : Keyed t
  exact_ : ∀ key entity value, ((key, entity), value) ∈ t ↔
    ∃ r ∈ rows, r.entity = entity ∧ (key, value) ∈ entries r.fields

theorem mem_removes {t : Tree (κ × Nat) ν} {ks : List κ} {e : Nat} {entry : (κ × Nat) × ν} :
    entry ∈ editBatch t (ks.map fun k => .remove (k, e)) ↔
      entry ∈ t ∧ ∀ k ∈ ks, entry.1 ≠ (k, e) := by
  induction ks generalizing t with
  | nil => simp [editBatch]
  | cons k rest ih =>
    have := ih (t := without (k, e) t)
    simp only [editBatch, List.map_cons, List.foldl_cons, apply] at this ⊢
    rw [this, mem_without]
    simp only [List.mem_cons, forall_eq_or_imp, and_assoc]

theorem mem_puts {t : Tree (κ × Nat) ν} {es : Tree κ ν} (keyed : Keyed es) {e : Nat}
    {entry : (κ × Nat) × ν} :
    entry ∈ editBatch t (es.map fun x => .put (x.1, e) x.2) ↔
      (∃ x ∈ es, entry = ((x.1, e), x.2)) ∨ entry ∈ t ∧ ∀ x ∈ es, entry.1 ≠ (x.1, e) := by
  induction es generalizing t with
  | nil => simp [editBatch]
  | cons x rest ih =>
    have ⟨first, others⟩ := List.pairwise_cons.1 keyed
    have := ih (t := (((x.1, e), x.2) :: without (x.1, e) t)) others
    simp only [editBatch, List.map_cons, List.foldl_cons, apply] at this ⊢
    rw [this]
    simp only [List.mem_cons, mem_without, forall_eq_or_imp]
    constructor
    · rintro (⟨y, hy, rfl⟩ | ⟨rfl | ⟨held, other⟩, unlike⟩)
      · exact .inl ⟨y, .inr hy, rfl⟩
      · exact .inl ⟨x, .inl rfl, rfl⟩
      · exact .inr ⟨held, other, unlike⟩
    · rintro (⟨y, rfl | hy, rfl⟩ | ⟨held, other, unlike⟩)
      · refine .inr ⟨.inl rfl, fun z hz same => first z hz ?_⟩
        exact (Prod.mk.inj same).1
      · exact .inl ⟨y, hy, rfl⟩
      · exact .inr ⟨.inr ⟨held, other⟩, unlike⟩

/-- One change moves its entity's entries and nobody else's. -/
theorem index_follows_a_change {entries : φ → Tree κ ν} (distinct : ∀ f, Keyed (entries f))
    {scope : Nat → Nat} {t : Tree (κ × Nat) ν} {rows : Image φ} {c : Change φ}
    (index : IsIndexOf entries t rows) (ready : Ready rows c) :
    IsIndexOf entries (editBatch t (indexEdits entries c)) (stepRow scope rows c) := by
  refine ⟨keyed_editBatch index.keyed _, fun key entity value => ?_⟩
  have split : editBatch t (indexEdits entries c) =
      editBatch (editBatch t ((((c.before.map entries).getD []).map Prod.fst).map
        fun k => .remove (k, c.entity)))
        (((c.after.map entries).getD []).map fun x => .put (x.1, c.entity) x.2) := by
    simp [editBatch, indexEdits, List.foldl_append, List.map_map, Function.comp_def]
  have keyed : Keyed ((c.after.map entries).getD []) := by
    cases c.after with
    | none => exact List.Pairwise.nil
    | some f => exact distinct f
  rw [split, mem_puts keyed, mem_removes, index.exact_]
  -- Nothing the entity had survives the removals.
  have retired : ∀ r ∈ rows, r.entity = entity → (key, value) ∈ entries r.fields →
      (∀ k ∈ ((c.before.map entries).getD []).map Prod.fst, (key, entity) ≠ (k, c.entity)) →
        entity ≠ c.entity := by
    rintro r hr rfl posted unlike same
    have before := ready r hr same
    refine unlike key ?_ (by rw [same])
    simp only [before, Option.map_some, Option.getD_some, List.mem_map]
    exact ⟨_, posted, rfl⟩
  cases after : c.after with
  | none =>
    simp only [Option.map_none, Option.getD_none, List.not_mem_nil, false_and, exists_false,
      false_or, stepRow, after, List.mem_filter, decide_eq_true_eq]
    constructor
    · rintro ⟨⟨⟨r, hr, en, posted⟩, unlike⟩, _⟩
      exact ⟨r, ⟨hr, en ▸ retired r hr en posted unlike⟩, en, posted⟩
    · rintro ⟨r, ⟨hr, other⟩, en, posted⟩
      refine ⟨⟨⟨r, hr, en, posted⟩, fun k _ same => other ?_⟩, fun _ h => h.elim⟩
      exact en.trans (Prod.mk.inj same).2
  | some f =>
    simp only [Option.map_some, Option.getD_some, stepRow, after, List.mem_cons, List.mem_filter,
      decide_eq_true_eq]
    constructor
    · rintro (⟨x, hx, same⟩ | ⟨⟨⟨r, hr, en, posted⟩, unlike⟩, _⟩)
      · simp only [Prod.mk.injEq] at same
        obtain ⟨⟨rfl, rfl⟩, rfl⟩ := same
        exact ⟨_, .inl rfl, rfl, hx⟩
      · exact ⟨r, .inr ⟨hr, en ▸ retired r hr en posted unlike⟩, en, posted⟩
    · rintro ⟨r, rfl | ⟨hr, other⟩, en, posted⟩
      · exact .inl ⟨_, posted, by rw [← en]⟩
      · have apart : ∀ k, (key, entity) ≠ (k, c.entity) := fun k same =>
          other (en.trans (Prod.mk.inj same).2)
        exact .inr ⟨⟨⟨r, hr, en, posted⟩, fun k _ => apart k⟩, fun x _ => apart x.1⟩

theorem index_follows_a_run {entries : φ → Tree κ ν} (distinct : ∀ f, Keyed (entries f))
    {scope : Nat → Nat} {cs : List (Change φ)} {t : Tree (κ × Nat) ν} {rows : Image φ}
    (index : IsIndexOf entries t rows) (run : Run scope rows cs) :
    IsIndexOf entries (editBatch t (cs.flatMap (indexEdits entries)))
      (cs.foldl (stepRow scope) rows) := by
  induction cs generalizing t rows with
  | nil => exact index
  | cons c rest ih =>
    have := ih (index_follows_a_change distinct (scope := scope) index run.1) run.2
    simpa [editBatch, List.foldl_append] using this

/-- **An index fed a commit holds exactly the committed rows.** -/
theorem a_commit_keeps_the_index {entries : φ → Tree κ ν} (distinct : ∀ f, Keyed (entries f))
    {t : Tree (κ × Nat) ν} {old new : Image φ} (oneOld : OneRow old) (oneNew : OneRow new)
    (index : IsIndexOf entries t old) {changes : List (Change φ)}
    (exact_ : Exact old new changes) : IsIndexOf entries (feedIndex entries t changes) new := by
  have ⟨run, reached⟩ := feed_reaches_the_commit oneOld oneNew exact_
  have fed := index_follows_a_run distinct index run
  exact ⟨fed.keyed, fun key entity value => (fed.exact_ key entity value).trans
    (exists_congr fun _ => and_congr_left fun _ => reached.mem_iff)⟩

/-- **After any history of commits an index is a scan of the head.** -/
theorem every_history_keeps_the_index [DecidableEq φ] {entries : φ → Tree κ ν}
    (distinct : ∀ f, Keyed (entries f)) {heads : List (Image φ)} (one : ∀ rows ∈ heads, OneRow rows) :
    let fed := heads.foldl (fun (state : Tree (κ × Nat) ν × Image φ) new =>
      (feedIndex entries state.1 (changesOf state.2 new), new)) ([], [])
    IsIndexOf entries fed.1 fed.2 := by
  suffices ∀ (state : Tree (κ × Nat) ν × Image φ), OneRow state.2 →
      IsIndexOf entries state.1 state.2 →
      IsIndexOf entries
        (heads.foldl (fun state new => (feedIndex entries state.1 (changesOf state.2 new), new))
          state).1
        (heads.foldl (fun state new => (feedIndex entries state.1 (changesOf state.2 new), new))
          state).2 from this ([], []) List.Pairwise.nil ⟨List.Pairwise.nil, by simp⟩
  induction heads with
  | nil => exact fun _ _ index => index
  | cons new _ ih =>
    intro state oneOld index
    have oneNew := one new List.mem_cons_self
    exact ih (fun rows held => one rows (List.mem_cons_of_mem _ held)) _ oneNew
      (a_commit_keeps_the_index distinct oneOld oneNew index
        (the_change_list_is_exact oneOld oneNew))

/-- The entities an index answers for the keys and values `wanted` picks:
a key range, the boxes meeting a box, the intervals a point stabs. -/
def probe (wanted : κ → ν → Bool) (t : Tree (κ × Nat) ν) : List Nat :=
  (t.filter fun entry => wanted entry.1.1 entry.2).map fun entry => entry.1.2

omit [DecidableEq κ] in
/-- **A probe's candidates are exactly the rows a scan picks**: none is
missed, none is stale. -/
theorem a_probe_is_a_scan {entries : φ → Tree κ ν} {t : Tree (κ × Nat) ν} {rows : Image φ}
    (index : IsIndexOf entries t rows) (wanted : κ → ν → Bool) (entity : Nat) :
    entity ∈ probe wanted t ↔
      ∃ r ∈ rows, r.entity = entity ∧ (entries r.fields).any fun x => wanted x.1 x.2 := by
  simp only [probe, List.mem_map, List.mem_filter, Prod.exists, List.any_eq_true]
  constructor
  · rintro ⟨key, e, value, ⟨held, picks⟩, rfl⟩
    obtain ⟨r, hr, en, posted⟩ := (index.exact_ key e value).1 held
    exact ⟨r, hr, en, key, value, posted, picks⟩
  · rintro ⟨r, hr, en, key, value, posted, picks⟩
    exact ⟨key, entity, value, ⟨(index.exact_ key entity value).2 ⟨r, hr, en, posted⟩, picks⟩, rfl⟩

/-! ## What the feed may not do -/

/-- An ordered index over one number. -/
def ordered (value : Nat) : Tree Nat Unit := [(value, ())]

/-- Installing before retiring: a rekey whose destination row is fed first
posts the value and then retires it, so the entity leaves the index. -/
theorem installing_first_loses_a_rekeyed_row :
    let old : Image Nat := [⟨7, 2, 0, 30⟩]
    let new : Image Nat := [⟨7, 1, 0, 30⟩]
    let installed : List (Change Nat) := [⟨1, 7, none, some 30⟩, ⟨2, 7, some 30, none⟩]
    let t : Tree (Nat × Nat) Unit := [((30, 7), ())]
    Exact old new installed ∧
      probe (fun _ _ => true) (editBatch t (installed.flatMap (indexEdits ordered))) = [] ∧
      probe (fun _ _ => true) (feedIndex ordered t installed) = [7] := by
  refine ⟨?_, by decide, by decide⟩
  constructor
  · decide
  · decide
  · decide
  · intro cluster entity unlike
    by_cases first : cluster = 1 ∧ entity = 7
    · exact ⟨_, List.mem_cons_self, first.1.symm, first.2.symm⟩
    · by_cases second : cluster = 2 ∧ entity = 7
      · exact ⟨_, List.mem_cons_of_mem _ List.mem_cons_self, second.1.symm, second.2.symm⟩
      · refine absurd ?_ unlike
        have a : cellAt ([⟨7, 2, 0, 30⟩] : Image Nat) cluster entity = none :=
          cellAt_none.2 (by simp; omega)
        have b : cellAt ([⟨7, 1, 0, 30⟩] : Image Nat) cluster entity = none :=
          cellAt_none.2 (by simp; omega)
        rw [a, b]
  · decide

end Commits
end IndexFeed
