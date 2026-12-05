/-
Newest-first membership search for a publication's unresolved allocations.

Mirrors
  crates/worth-relational-storage/src/storage/substrate/record_arena/arena/
    extra_allocations.rs
      `MembershipResolver::visit`                    -> `step`
      `RecordArena::resolve_extra_allocations`       -> `search`
  crates/worth-relational-storage/src/storage/substrate/shared_column/
    allocation.rs
      `SharedColumn::search_allocations_newest_first` -> `search rs.reverse`
      (`visit_allocations`, index order)             -> `search rs`

An incremental region publication must know which of a commit's new
allocations were already reachable from the predecessor. An allocation that is
unique, or born after the predecessor was sealed, is proven new. Every other
one is "unresolved", and `resolve_extra_allocations` searches the
predecessor's records for it, stopping once nothing remains unresolved.

A created record's struct field keys are shared with the installed layout, so
they are never unique, and they are older than the seal. After the first such
create, their only prior holders are the most recently created records. The
index-order search walked every older record before reaching them, so each
create cost O(partition size). The search now visits the newest records first.

The model shows:

  * `mem_remaining`, `remaining_perm`, `remaining_reverse`: which allocations
    remain unresolved depends only on which records are searched, never on
    their order, so newest-first resolution classifies exactly as before;
  * `steps_le_covering_prefix`: the search stops within any prefix of its
    order that holds every unresolved allocation;
  * `newest_holder_one_step`: when the newest record holds every unresolved
    allocation, the newest-first search opens that one record;
  * `oldest_first_walks_every_older_record`: in the same state the index-order
    search opens every record, which is the defect;
  * `vector_*`: the Rust court's shape (`created_slot_locality`), decided.
-/

-- proof-mirror: crates/worth-relational-storage/src/storage/substrate/record_arena/arena/extra_allocations.rs:110-133 sha256:8b61d80aa6861410c11c3fe89d178bda35bf60dfa4f64edbe408fa4164e58fe8
-- proof-mirror: crates/worth-relational-storage/src/storage/substrate/record_arena/arena/extra_allocations.rs:294-342 sha256:dfd81975d4ad7f4989dd91e6bc0e9e3bbb58a6e960b95a0e61cf1dff1537ca02
-- proof-mirror: crates/worth-relational-storage/src/storage/substrate/shared_column/allocation.rs:29-133 sha256:ef4541c7d01f9d9ef2d48b0af03b96fd249ea7ce5070f32abafa0082584f7cc8

namespace NewestFirstMembership

/-- One prior record: the allocation ids reachable from its carrier. -/
abbrev Record := List Nat

/-- `MembershipResolver::visit` over one record: drop every unresolved id the
record holds. -/
def step (unresolved : List Nat) (record : Record) : List Nat :=
  unresolved.filter (fun id => !record.contains id)

/-- `resolve_extra_allocations`: visit records in order, stopping once nothing
is unresolved. Returns the records opened and the ids still unresolved. -/
def search : List Record → List Nat → Nat × List Nat
  | [], unresolved => (0, unresolved)
  | record :: rest, unresolved =>
    if unresolved.isEmpty then (0, unresolved)
    else
      let next := search rest (step unresolved record)
      (next.1 + 1, next.2)

theorem mem_step {id : Nat} {unresolved : List Nat} {record : Record} :
    id ∈ step unresolved record ↔ id ∈ unresolved ∧ id ∉ record := by
  simp [step, List.mem_filter]

/-- An id stays unresolved exactly when it was unresolved and no searched
record holds it. -/
theorem mem_remaining (records : List Record) (unresolved : List Nat) (id : Nat) :
    id ∈ (search records unresolved).2 ↔
      id ∈ unresolved ∧ ∀ record ∈ records, id ∉ record := by
  induction records generalizing unresolved with
  | nil => simp [search]
  | cons record rest ih =>
    by_cases empty : unresolved.isEmpty
    · have : unresolved = [] := List.isEmpty_iff.mp empty
      subst this
      simp [search]
    · simp only [search, empty, Bool.false_eq_true, ↓reduceIte]
      rw [ih, mem_step]
      simp only [List.mem_cons, forall_eq_or_imp]
      constructor
      · rintro ⟨⟨u, r⟩, rest'⟩; exact ⟨u, r, rest'⟩
      · rintro ⟨u, r, rest'⟩; exact ⟨⟨u, r⟩, rest'⟩

/-- Exactness: any visiting order resolves the same ids. -/
theorem remaining_perm {records other : List Record} (perm : records.Perm other)
    (unresolved : List Nat) (id : Nat) :
    id ∈ (search records unresolved).2 ↔ id ∈ (search other unresolved).2 := by
  rw [mem_remaining, mem_remaining]
  constructor
  · rintro ⟨u, absent⟩
    exact ⟨u, fun record held => absent record (perm.mem_iff.mpr held)⟩
  · rintro ⟨u, absent⟩
    exact ⟨u, fun record held => absent record (perm.mem_iff.mp held)⟩

theorem remaining_reverse (records : List Record) (unresolved : List Nat) (id : Nat) :
    id ∈ (search records.reverse unresolved).2 ↔ id ∈ (search records unresolved).2 :=
  remaining_perm (List.reverse_perm records) unresolved id

theorem search_empty (records : List Record) : search records [] = (0, []) := by
  cases records <;> simp [search]

/-- Step bound: the search opens no more records than any prefix of its order
that holds every unresolved id. -/
theorem steps_le_covering_prefix (pre post : List Record) (unresolved : List Nat)
    (covers : ∀ id ∈ unresolved, ∃ record ∈ pre, id ∈ record) :
    (search (pre ++ post) unresolved).1 ≤ pre.length := by
  induction pre generalizing unresolved with
  | nil =>
    cases unresolved with
    | nil => simp [search_empty]
    | cons id _ =>
      obtain ⟨_, held, _⟩ := covers id (List.mem_cons_self ..)
      simp at held
  | cons record rest ih =>
    by_cases empty : unresolved.isEmpty
    · simp [search, empty]
    · simp only [List.cons_append, search, empty, Bool.false_eq_true, ↓reduceIte,
        List.length_cons]
      have : (search (rest ++ post) (step unresolved record)).1 ≤ rest.length := by
        apply ih
        intro id held
        obtain ⟨u, absent⟩ := mem_step.mp held
        obtain ⟨holder, inPre, has⟩ := covers id u
        rcases List.mem_cons.mp inPre with same | later
        · subst same; exact absurd has absent
        · exact ⟨holder, later, has⟩
      omega

/-- The newest prior record holds every unresolved id: newest-first opens it
alone. -/
theorem newest_holder_one_step (older : List Record) (newest : Record)
    (unresolved : List Nat) (held : ∀ id ∈ unresolved, id ∈ newest) :
    (search (older ++ [newest]).reverse unresolved).1 ≤ 1 := by
  have := steps_le_covering_prefix [newest] older.reverse unresolved
    (fun id u => ⟨newest, List.mem_singleton_self _, held id u⟩)
  simpa [List.reverse_append] using this

/-- The defect: when no older record holds the unresolved ids, the index-order
search opens every older record before the newest one. -/
theorem oldest_first_walks_every_older_record (older : List Record) (newest : Record)
    (unresolved : List Nat) (nonempty : unresolved ≠ [])
    (absent : ∀ record ∈ older, ∀ id ∈ unresolved, id ∉ record) :
    older.length + 1 ≤ (search (older ++ [newest]) unresolved).1 := by
  induction older with
  | nil =>
    have : unresolved.isEmpty = false := by
      cases unresolved with
      | nil => exact absurd rfl nonempty
      | cons _ _ => rfl
    simp [search, this]
  | cons record rest ih =>
    have kept : step unresolved record = unresolved := by
      apply List.filter_eq_self.mpr
      intro id u
      simpa using absent record (List.mem_cons_self ..) id u
    have : unresolved.isEmpty = false := by
      cases unresolved with
      | nil => exact absurd rfl nonempty
      | cons _ _ => rfl
    simp only [List.cons_append, search, this, Bool.false_eq_true, ↓reduceIte, kept,
      List.length_cons]
    have := ih (fun r inRest => absent r (List.mem_cons_of_mem _ inRest))
    omega

/-- The court's shape: `n - 1` records with their own key ids, then the newest
record holding the retained layout keys `[1, 2]`. -/
def courtRecords (n : Nat) : List Record :=
  (List.range (n - 1)).map (fun index => [100 + index]) ++ [[1, 2]]

/-- At every population, as the court checks at 64 and 1024 records. -/
theorem vector_newest_first (n : Nat) : (search (courtRecords n).reverse [1, 2]).1 = 1 := by
  simp [courtRecords, List.reverse_append, search, step, search_empty]

theorem vector_oldest_first :
    (search (courtRecords 64) [1, 2]).1 = 64 := by
  decide

theorem vector_same_classification :
    (search (courtRecords 64).reverse [1, 2, 7]).2 = [7] ∧
      (search (courtRecords 64) [1, 2, 7]).2 = [7] := by
  decide

end NewestFirstMembership
