import IndexFeed

/-
The text corpus, kept by replacing whole documents.

A corpus is four trees: documents by scope and entity, postings by scope,
term and entity, the scope that holds each entity, and the number of
documents per scope. A batch keeps the last edit of each entity, finds the
old document through the third tree, and edits all four.

* `held_is_the_document`: the old document found is the one the entity has.
* `the_last_edit_decides`: replaying a batch edit by edit ends where its last
  edit per entity does.
* `a_batch_keeps_the_corpus`: each batch leaves the corpus a fresh indexing
  of the resulting documents would build, counts and locations included.
* `a_commit_keeps_the_corpus`, `every_history_keeps_the_corpus`: so does the
  feed of a commit, and of any history from the empty corpus.
-/

/- Assumptions & Code-Path Map
System guarantee: after any history of commits the corpus is the one a fresh
indexing of the head's rows would build (`every_history_keeps_the_corpus`).

Assumptions:
  A1 The trees and the feed behave as IndexFeed.lean states.
  A2 A document is a list of tokens, and its scope is the one the feed passes
     beside the change: `text_tokens` (crates/worth-relational/src/indexes/text.rs)
     and `scope_of` (crates/worth-relational/src/commit/feed.rs). Numbers
     stand for lower-cased words.
  A3 Counts, lengths and frequencies stay below their integer types' limits.
  Reachability: `feed_vector_conforms` (IndexVectors.lean) replaces, moves and
  drops documents, and empties and refills a scope.

Modeled Rust paths: crates/worth-authz/src/ranking/corpus.rs
  (`ScopedCorpus::edit_batch`, `replace_documents`, `edit_scopes`),
  crates/worth-relational/src/indexes/text.rs (`TextIndex::update`).

Unmodeled Rust paths: flushing and reopening the four roots
  (crates/worth-authz/src/ranking/store.rs), exercised by
  courts/dst-court/tests/suite/index_corpus_dst.rs.

Rust witnesses:
  courts/dst-court/tests/suite/index_corpus_dst.rs::index_corpus_dst
-/

namespace TextCorpus

open IndexFeed

/-! ## The corpus: four trees fed by whole-document replacements -/

/-- A document's disclosure scope and its tokens. -/
abbrev Text := Nat × List Nat

/-- The indexed documents, one per entity: a row whose fields are its text.
Its own cluster and scope fields are unused and zero. -/
abbrev Docs := Image Text

/-- The distinct terms of a document. -/
def terms : List Nat → List Nat
  | [] => []
  | token :: rest => if token ∈ terms rest then terms rest else token :: terms rest

theorem mem_terms {tokens : List Nat} {term : Nat} : term ∈ terms tokens ↔ term ∈ tokens := by
  induction tokens with
  | nil => simp [terms]
  | cons token rest ih =>
    unfold terms
    split
    · rename_i held
      simp only [List.mem_cons, ih]
      exact ⟨.inr, fun h => h.elim (fun same => same ▸ ih.1 (same ▸ held)) id⟩
    · simp only [List.mem_cons, ih]

theorem terms_nodup (tokens : List Nat) : (terms tokens).Nodup := by
  induction tokens with
  | nil => exact List.Pairwise.nil
  | cons token rest ih =>
    unfold terms
    split
    · exact ih
    · exact List.nodup_cons.2 ⟨‹_›, ih⟩

structure Corpus where
  /-- `(scope, entity)` to the document's tokens. -/
  documents : Tree (Nat × Nat) (List Nat)
  /-- `((scope, term), entity)` to the term's frequency. -/
  postings : Tree ((Nat × Nat) × Nat) Nat
  /-- An entity to the scope that holds its document. -/
  located : Tree Nat Nat
  /-- A scope to the number of its documents; an empty scope has no entry. -/
  scopes : Tree Nat Nat

def Corpus.empty : Corpus := ⟨[], [], [], []⟩

def documentEntry (doc : Text) : Tree Nat (List Nat) := [(doc.1, doc.2)]

def postingEntries (doc : Text) : Tree (Nat × Nat) Nat :=
  (terms doc.2).map fun term => ((doc.1, term), doc.2.count term)

/-- The document the corpus holds for an entity, found through `located`. -/
def Corpus.held (c : Corpus) (entity : Nat) : Option Text :=
  (get c.located entity).bind fun scope =>
    (get c.documents (scope, entity)).map fun tokens => (scope, tokens)

abbrev TextEdit := Nat × Option Text

/-- The last edit of each entity. -/
def latest (edits : List TextEdit) : Tree Nat (Option Text) :=
  editBatch [] (edits.map fun edit => .put edit.1 edit.2)

/-- One entity's old document beside its new one. -/
def swaps (c : Corpus) (edits : List TextEdit) : List (Change Text) :=
  (latest edits).map fun edit => ⟨0, edit.1, c.held edit.1, edit.2⟩

def locatedEdits (c : Change Text) : List (Edit Nat Nat) :=
  match c.after with
  | some doc => if c.before.map Prod.fst = some doc.1 then [] else [.put c.entity doc.1]
  | none => if c.before.isSome then [.remove c.entity] else []

def holds (scope : Nat) (doc : Option Text) : Int :=
  if doc.map Prod.fst = some scope then 1 else 0

/-- Arrivals less departures of one scope. -/
def net (changes : List (Change Text)) (scope : Nat) : Int :=
  (changes.map fun c => holds scope c.after - holds scope c.before).sum

/-- A count written back: nothing where it stands still, no entry at zero. -/
def scopeEdit (counts : Tree Nat Nat) (changes : List (Change Text)) (scope : Nat) :
    Option (Edit Nat Nat) :=
  if net changes scope = 0 then none
  else match (((get counts scope).getD 0 : Nat) + net changes scope).toNat with
    | 0 => some (.remove scope)
    | count => some (.put scope count)

def touched (changes : List (Change Text)) : List Nat :=
  changes.flatMap fun c => (c.before.map Prod.fst).toList ++ (c.after.map Prod.fst).toList

/-- `ScopedCorpus::edit_batch`: every edit planned against the corpus as it
was, the four trees replaced together. -/
def Corpus.editBatch (c : Corpus) (edits : List TextEdit) : Corpus :=
  let changes := swaps c edits
  { documents := IndexFeed.editBatch c.documents (changes.flatMap (indexEdits documentEntry))
    postings := IndexFeed.editBatch c.postings (changes.flatMap (indexEdits postingEntries))
    located := IndexFeed.editBatch c.located (changes.flatMap locatedEdits)
    scopes := IndexFeed.editBatch c.scopes ((touched changes).filterMap (scopeEdit c.scopes changes)) }

def inScope (scope : Nat) (doc : Row Text) : Bool := doc.fields.1 = scope

/-- The four trees hold exactly what indexing the documents afresh would. -/
structure IsCorpusOf (c : Corpus) (docs : Docs) : Prop where
  one : OneRow docs
  documents : IsIndexOf documentEntry c.documents docs
  postings : IsIndexOf postingEntries c.postings docs
  locatedKeyed : Keyed c.located
  located : ∀ entity scope, (entity, scope) ∈ c.located ↔
    ∃ d ∈ docs, d.entity = entity ∧ d.fields.1 = scope
  scopesKeyed : Keyed c.scopes
  scopes : ∀ scope count, (scope, count) ∈ c.scopes ↔
    count = docs.countP (inScope scope) ∧ 0 < count

theorem documentEntry_keyed (doc : Text) : Keyed (documentEntry doc) := by
  simp [Keyed, documentEntry]

theorem postingEntries_keyed (doc : Text) : Keyed (postingEntries doc) := by
  refine List.Pairwise.map _ ?_ (terms_nodup doc.2)
  intro a b unlike same
  exact unlike (Prod.mk.inj same).2

def docAt (docs : Docs) (entity : Nat) : Option Text :=
  (docs.find? fun d => decide (d.entity = entity)).map Row.fields

theorem docAt_some {docs : Docs} (one : OneRow docs) {entity : Nat} {doc : Text} :
    docAt docs entity = some doc ↔ ∃ d ∈ docs, d.entity = entity ∧ d.fields = doc := by
  simp only [docAt, Option.map_eq_some_iff]
  constructor
  · rintro ⟨d, found, rfl⟩
    exact ⟨d, List.mem_of_find?_eq_some found, by simpa using List.find?_some found, rfl⟩
  · rintro ⟨d, held, rfl, rfl⟩
    cases found : docs.find? fun s => decide (s.entity = d.entity) with
    | none => exact absurd (List.find?_eq_none.1 found _ held) (by simp)
    | some s =>
      have same : s.entity = d.entity := by simpa using List.find?_some found
      exact ⟨s, rfl, by rw [one_row one (List.mem_of_find?_eq_some found) held same]⟩

/-- A refined corpus finds through `located` the document its entity has. -/
theorem held_is_the_document {c : Corpus} {docs : Docs} (corpus : IsCorpusOf c docs)
    (entity : Nat) : c.held entity = docAt docs entity := by
  apply Option.ext
  intro doc
  rw [docAt_some corpus.one]
  simp only [Corpus.held, Option.bind_eq_some_iff, Option.map_eq_some_iff,
    get_eq_some corpus.locatedKeyed, corpus.located, get_eq_some corpus.documents.keyed,
    corpus.documents.exact_, documentEntry, List.mem_singleton, Prod.mk.injEq]
  constructor
  · rintro ⟨scope, _, tokens, ⟨d, hd, rfl, rfl, rfl⟩, rfl⟩
    exact ⟨d, hd, rfl, rfl⟩
  · rintro ⟨d, hd, rfl, rfl⟩
    exact ⟨_, ⟨d, hd, rfl, rfl⟩, _, ⟨d, hd, rfl, rfl, rfl⟩, rfl⟩

abbrev replace : Docs → Change Text → Docs := stepRow fun _ => 0

theorem latest_keyed (edits : List TextEdit) : Keyed (latest edits) :=
  keyed_editBatch List.Pairwise.nil _

theorem swaps_apart (c : Corpus) (edits : List TextEdit) :
    (swaps c edits).Pairwise fun a b => a.entity ≠ b.entity :=
  List.Pairwise.map _ (fun _ _ unlike => unlike) (latest_keyed edits)

/-- Entity by entity, the changes replace what the documents hold. -/
def Meets (docs : Docs) (changes : List (Change Text)) : Prop :=
  ∀ c ∈ changes, c.before = docAt docs c.entity

theorem ready_of_meets {docs : Docs} (one : OneRow docs) {c : Change Text}
    (meets : c.before = docAt docs c.entity) : Ready docs c := fun d hd same => by
  rw [meets, docAt_some one]; exact ⟨d, hd, same, rfl⟩

theorem docAt_replace {docs : Docs} (one : OneRow docs) {c : Change Text} {entity : Nat}
    (unlike : c.entity ≠ entity) : docAt (replace docs c) entity = docAt docs entity := by
  apply Option.ext
  intro doc
  rw [docAt_some (oneRow_step one c), docAt_some one]
  refine exists_congr fun d => ?_
  unfold stepRow
  cases c.after with
  | none =>
    simp only [List.mem_filter, decide_eq_true_eq]
    exact ⟨fun h => ⟨h.1.1, h.2⟩, fun h => ⟨⟨h.1, fun same => unlike (same ▸ h.2.1)⟩, h.2⟩⟩
  | some f =>
    simp only [List.mem_cons, List.mem_filter, decide_eq_true_eq]
    constructor
    · rintro ⟨rfl | held, en, fields⟩
      · exact absurd en unlike
      · exact ⟨held.1, en, fields⟩
    · rintro ⟨held, en, fields⟩
      exact ⟨.inr ⟨held, fun same => unlike (same ▸ en)⟩, en, fields⟩

theorem meets_replace {docs : Docs} (one : OneRow docs) {c : Change Text}
    {rest : List (Change Text)} (first : ∀ d ∈ rest, c.entity ≠ d.entity)
    (meets : Meets docs rest) : Meets (replace docs c) rest := fun d hd => by
  rw [docAt_replace one (first d hd)]; exact meets d hd

theorem run_of_meets {docs : Docs} (one : OneRow docs) {changes : List (Change Text)}
    (apart : changes.Pairwise fun a b => a.entity ≠ b.entity) (meets : Meets docs changes) :
    Run (fun _ => 0) docs changes :=
  run_installs apart fun c hc => ready_of_meets one (meets c hc)

/-! ### `located` -/

theorem located_follows {t : Tree Nat Nat} {docs : Docs} (one : OneRow docs) (keyed : Keyed t)
    (index : ∀ e s, (e, s) ∈ t ↔ ∃ d ∈ docs, d.entity = e ∧ d.fields.1 = s) {c : Change Text}
    (meets : c.before = docAt docs c.entity) (entity scope : Nat) :
    (entity, scope) ∈ editBatch t (locatedEdits c) ↔
      ∃ d ∈ replace docs c, d.entity = entity ∧ d.fields.1 = scope := by
  have gone : ∀ e s, (e, s) ∈ without c.entity t ↔
      ∃ d ∈ docs.filter (fun r => decide (r.entity ≠ c.entity)), d.entity = e ∧ d.fields.1 = s := by
    intro e s
    simp only [mem_without, index, List.mem_filter, decide_eq_true_eq]
    constructor
    · rintro ⟨⟨d, hd, en, sc⟩, other⟩
      exact ⟨d, ⟨hd, en ▸ other⟩, en, sc⟩
    · rintro ⟨d, ⟨hd, other⟩, en, sc⟩
      exact ⟨⟨d, hd, en, sc⟩, en ▸ other⟩
  unfold locatedEdits replace stepRow
  cases after : c.after with
  | none =>
    cases before : c.before with
    | some doc => simpa [IndexFeed.editBatch, apply] using gone entity scope
    | none =>
      have vacant : ∀ d ∈ docs, d.entity ≠ c.entity := fun d hd same => by
        have := (docAt_some one).2 ⟨d, hd, same, rfl⟩
        rw [← meets, before] at this; cases this
      rw [List.filter_eq_self.2 (by simpa using vacant)]
      simpa [IndexFeed.editBatch] using index entity scope
  | some doc =>
    simp only [List.mem_cons, exists_eq_or_imp]
    split
    · rename_i still
      obtain ⟨prior, before, same⟩ := Option.map_eq_some_iff.1 still
      obtain ⟨d, hd, en, rfl⟩ := (docAt_some one).1 (meets ▸ before)
      have : (entity, scope) ∈ t ↔ (entity, scope) ∈ without c.entity t ∨
          c.entity = entity ∧ doc.1 = scope := by
        rw [mem_without]
        constructor
        · intro held
          by_cases own : entity = c.entity
          · subst own
            refine .inr ⟨rfl, ?_⟩
            rw [← same]
            exact keyed_unique keyed ((index _ _).2 ⟨d, hd, en, rfl⟩) held
          · exact .inl ⟨held, own⟩
        · rintro (held | ⟨rfl, rfl⟩)
          · exact held.1
          · exact (index _ _).2 ⟨d, hd, en, same⟩
      simp only [IndexFeed.editBatch, List.foldl_nil, this, gone]
      exact Or.comm
    · simp only [IndexFeed.editBatch, List.foldl_cons, List.foldl_nil, apply, List.mem_cons, gone,
        Prod.mk.injEq]
      exact or_congr (and_congr eq_comm eq_comm) Iff.rfl

theorem located_follows_all {changes : List (Change Text)}
    (apart : changes.Pairwise fun a b => a.entity ≠ b.entity) {t : Tree Nat Nat} {docs : Docs}
    (one : OneRow docs) (keyed : Keyed t) (meets : Meets docs changes)
    (index : ∀ e s, (e, s) ∈ t ↔ ∃ d ∈ docs, d.entity = e ∧ d.fields.1 = s) (entity scope : Nat) :
    (entity, scope) ∈ editBatch t (changes.flatMap locatedEdits) ↔
      ∃ d ∈ changes.foldl replace docs, d.entity = entity ∧ d.fields.1 = scope := by
  induction changes generalizing t docs with
  | nil => exact index entity scope
  | cons c rest ih =>
    have ⟨first, apart'⟩ := List.pairwise_cons.1 apart
    have := ih apart' (oneRow_step one c) (keyed_editBatch keyed (locatedEdits c))
      (meets_replace one first fun d hd => meets d (List.mem_cons_of_mem _ hd))
      (located_follows one keyed index (meets c List.mem_cons_self))
    simpa [IndexFeed.editBatch, List.foldl_append] using this

/-! ### `scopes` -/

theorem count_without {docs : Docs} (one : OneRow docs) (entity scope : Nat) :
    ((docs.filter fun r => decide (r.entity ≠ entity)).countP (inScope scope) : Int) =
      docs.countP (inScope scope) - holds scope (docAt docs entity) := by
  induction docs with
  | nil => rfl
  | cons d rest ih =>
    have ⟨first, one'⟩ := List.pairwise_cons.1 one
    by_cases own : d.entity = entity
    · have others : (rest.filter fun r => decide (r.entity ≠ entity)) = rest :=
        List.filter_eq_self.2 fun r hr => by
          simpa using fun same : r.entity = entity => first r hr (own.trans same.symm)
      have found : docAt (d :: rest) entity = some d.fields := by simp [docAt, own]
      rw [List.filter_cons_of_neg (by simp [own]), others, found, List.countP_cons]
      by_cases at_ : d.fields.1 = scope <;> simp [holds, inScope, at_] <;> omega
    · have found : docAt (d :: rest) entity = docAt rest entity := by
        simp [docAt, own]
      have := ih one'
      rw [List.filter_cons_of_pos (by simp [own]), found, List.countP_cons, List.countP_cons]
      push_cast
      omega

theorem count_follows {changes : List (Change Text)}
    (apart : changes.Pairwise fun a b => a.entity ≠ b.entity) {docs : Docs} (one : OneRow docs)
    (meets : Meets docs changes) (scope : Nat) :
    ((changes.foldl replace docs).countP (inScope scope) : Int) =
      docs.countP (inScope scope) + net changes scope := by
  induction changes generalizing docs with
  | nil => simp [net]
  | cons c rest ih =>
    have ⟨first, apart'⟩ := List.pairwise_cons.1 apart
    have later := ih apart' (oneRow_step one c)
      (meets_replace one first fun d hd => meets d (List.mem_cons_of_mem _ hd))
    have now : ((replace docs c).countP (inScope scope) : Int) =
        docs.countP (inScope scope) + (holds scope c.after - holds scope c.before) := by
      have cut := count_without one c.entity scope
      rw [← meets c List.mem_cons_self] at cut
      unfold replace stepRow
      cases c.after with
      | none =>
        have none_at : holds scope none = 0 := rfl
        simp only [none_at]
        omega
      | some f =>
        simp only [List.countP_cons]
        by_cases at_ : f.1 = scope <;> simp [holds, inScope, at_] at cut ⊢ <;> omega
    simp only [List.foldl_cons, later, now, net, List.map_cons, List.sum_cons]
    omega

theorem net_untouched {changes : List (Change Text)} {scope : Nat}
    (unseen : scope ∉ touched changes) : net changes scope = 0 := by
  induction changes with
  | nil => rfl
  | cons c rest ih =>
    simp only [touched, List.flatMap_cons, List.mem_append, Option.mem_toList, not_or] at unseen
    have := ih unseen.2
    have left : holds scope c.before = 0 := ite_eq_right unseen.1.1
    have right : holds scope c.after = 0 := ite_eq_right unseen.1.2
    simp only [net, List.map_cons, List.sum_cons] at this ⊢
    omega

/-- Edits decided by their key alone act once per key, however often listed. -/
theorem mem_decided {counts : Tree Nat Nat} {changes : List (Change Text)} {t : Tree Nat Nat}
    {scopes : List Nat} {scope count : Nat} :
    (scope, count) ∈ editBatch t (scopes.filterMap (scopeEdit counts changes)) ↔
      if scope ∈ scopes ∧ scopeEdit counts changes scope ≠ none then
        scopeEdit counts changes scope = some (.put scope count)
      else (scope, count) ∈ t := by
  induction scopes generalizing t with
  | nil => simp [IndexFeed.editBatch]
  | cons s rest ih =>
    have shape : scopeEdit counts changes s = none ∨ scopeEdit counts changes s = some (.remove s) ∨
        ∃ n, scopeEdit counts changes s = some (.put s n) := by
      unfold scopeEdit
      split
      · exact .inl rfl
      · split
        · exact .inr (.inl rfl)
        · exact .inr (.inr ⟨_, rfl⟩)
    by_cases own : scope = s
    · subst own
      rcases shape with none | remove | ⟨n, put⟩
      · simp [none] at ih ⊢; exact ih
      · simp only [List.filterMap_cons, remove, IndexFeed.editBatch, List.foldl_cons, apply] at ih ⊢
        rw [ih]; simp [mem_without]
      · simp only [List.filterMap_cons, put, IndexFeed.editBatch, List.foldl_cons, apply] at ih ⊢
        rw [ih]; simp [mem_without, eq_comm]
    · rcases shape with none | remove | ⟨n, put⟩
      · simp only [List.filterMap_cons, none]; rw [ih]; simp [own]
      · simp only [List.filterMap_cons, remove, IndexFeed.editBatch, List.foldl_cons, apply] at ih ⊢
        rw [ih]; simp [mem_without, own]
      · simp only [List.filterMap_cons, put, IndexFeed.editBatch, List.foldl_cons, apply] at ih ⊢
        rw [ih]; simp [mem_without, own]

theorem scopes_follow {changes : List (Change Text)}
    (apart : changes.Pairwise fun a b => a.entity ≠ b.entity) {docs : Docs} (one : OneRow docs)
    (meets : Meets docs changes) {t : Tree Nat Nat} (keyed : Keyed t)
    (index : ∀ s n, (s, n) ∈ t ↔ n = docs.countP (inScope s) ∧ 0 < n) (scope count : Nat) :
    (scope, count) ∈ editBatch t ((touched changes).filterMap (scopeEdit t changes)) ↔
      count = (changes.foldl replace docs).countP (inScope scope) ∧ 0 < count := by
  have moved := count_follows apart one meets scope
  have before : (get t scope).getD 0 = docs.countP (inScope scope) := by
    cases found : get t scope with
    | some n => exact ((index _ _).1 ((get_eq_some keyed).1 found)).1
    | none =>
      have := get_eq_none.1 found (docs.countP (inScope scope))
      rw [index] at this
      simp only [Option.getD_none]
      omega
  rw [mem_decided]
  by_cases still : net changes scope = 0
  · have : scopeEdit t changes scope = none := by simp [scopeEdit, still]
    simp only [this, ne_eq, not_true_eq_false, and_false, ite_false, index]
    have : docs.countP (inScope scope) = (changes.foldl replace docs).countP (inScope scope) := by
      omega
    rw [this]
  · have seen : scope ∈ touched changes := Classical.byContradiction fun h =>
      still (net_untouched h)
    have : (((get t scope).getD 0 : Nat) + net changes scope).toNat =
        (changes.foldl replace docs).countP (inScope scope) := by rw [before]; omega
    simp only [scopeEdit, still, ite_false, this, seen, true_and]
    cases total : (changes.foldl replace docs).countP (inScope scope) with
    | zero => simp
    | succ n => simp [eq_comm]; omega

/-! ### The batch -/

theorem docs_perm {xs ys : Docs} (hx : OneRow xs) (hy : OneRow ys) (same : ∀ d, d ∈ xs ↔ d ∈ ys) :
    xs.Perm ys :=
  have nodup : ∀ {rows : Docs}, OneRow rows → rows.Nodup := fun h =>
    List.Pairwise.imp (fun unlike same => unlike (congrArg Row.entity same)) h
  perm_of_entries (nodup hx) (nodup hy) same

theorem corpus_of_perm {c : Corpus} {xs ys : Docs} (corpus : IsCorpusOf c xs) (one : OneRow ys)
    (same : xs.Perm ys) : IsCorpusOf c ys where
  one := one
  documents := ⟨corpus.documents.keyed, fun k e v => (corpus.documents.exact_ k e v).trans
    (exists_congr fun _ => and_congr_left fun _ => same.mem_iff)⟩
  postings := ⟨corpus.postings.keyed, fun k e v => (corpus.postings.exact_ k e v).trans
    (exists_congr fun _ => and_congr_left fun _ => same.mem_iff)⟩
  locatedKeyed := corpus.locatedKeyed
  located := fun e s => (corpus.located e s).trans
    (exists_congr fun _ => and_congr_left fun _ => same.mem_iff)
  scopesKeyed := corpus.scopesKeyed
  scopes := fun s n => by rw [corpus.scopes, same.countP_eq]

/-- One document replaced or dropped. -/
def edited (docs : Docs) (edit : TextEdit) : Docs := replace docs ⟨0, edit.1, none, edit.2⟩

theorem oneRow_edits {docs : Docs} (one : OneRow docs) (edits : List TextEdit) :
    OneRow (edits.foldl edited docs) := by
  induction edits generalizing docs with
  | nil => exact one
  | cons edit _ ih =>
    have : OneRow (edited docs edit) :=
      oneRow_step (scope := fun _ => 0) one ⟨0, edit.1, none, edit.2⟩
    exact ih this

/-- Replaying every edit ends where replaying each entity's last one does. -/
theorem the_last_edit_decides (docs : Docs) (edits : List TextEdit) (d : Row Text) :
    d ∈ edits.foldl edited docs ↔
      (d ∈ docs ∧ ∀ doc, (d.entity, doc) ∉ latest edits) ∨
        (d.entity, some d.fields) ∈ latest edits ∧ d = ⟨d.entity, 0, 0, d.fields⟩ := by
  suffices ∀ (seen : Tree Nat (Option Text)) (now : Docs), Keyed seen →
      (∀ d, d ∈ now ↔ (d ∈ docs ∧ ∀ doc, (d.entity, doc) ∉ seen) ∨
        (d.entity, some d.fields) ∈ seen ∧ d = ⟨d.entity, 0, 0, d.fields⟩) →
      ∀ d, d ∈ edits.foldl edited now ↔
        (d ∈ docs ∧ ∀ doc, (d.entity, doc) ∉
          editBatch seen (edits.map fun edit => .put edit.1 edit.2)) ∨
        (d.entity, some d.fields) ∈ editBatch seen (edits.map fun edit => .put edit.1 edit.2) ∧
          d = ⟨d.entity, 0, 0, d.fields⟩ from
    this [] docs List.Pairwise.nil (by simp) d
  induction edits with
  | nil => exact fun _ _ _ same => same
  | cons edit rest ih =>
    intro seen now keyed same
    refine ih (apply seen (.put edit.1 edit.2)) (edited now edit) (keyed_apply keyed _) fun r => ?_
    obtain ⟨e, doc⟩ := edit
    have stepped : r ∈ edited now (e, doc) ↔
        (r ∈ now ∧ r.entity ≠ e) ∨ doc = some r.fields ∧ r = ⟨e, 0, 0, r.fields⟩ := by
      have := after_distinct (scope := fun _ => 0) (rows := now) (cs := [⟨0, e, none, doc⟩])
        (by simp) (r := r)
      simpa [edited, eq_comm] using this
    rw [stepped, same]
    simp only [apply, List.mem_cons, mem_without, Prod.mk.injEq, not_or, not_and]
    by_cases own : r.entity = e
    · subst own
      simp only [ne_eq, not_true_eq_false, and_false, false_or, true_and, not_false_eq_true,
        implies_true, and_true, or_false]
      constructor
      · rintro ⟨rfl, shape⟩; exact .inr ⟨rfl, shape⟩
      · rintro (⟨_, never⟩ | ⟨rfl, shape⟩)
        · exact absurd rfl (never doc trivial)
        · exact ⟨rfl, shape⟩
    · have foreign : ¬ (r = ⟨e, 0, 0, r.fields⟩) := fun shape => own (by rw [shape])
      simp [own, foreign]

/-- **A batch of edits leaves the corpus a fresh indexing would build.** -/
theorem a_batch_keeps_the_corpus {c : Corpus} {docs : Docs} (corpus : IsCorpusOf c docs)
    (edits : List TextEdit) : IsCorpusOf (c.editBatch edits) (edits.foldl edited docs) := by
  have apart := swaps_apart c edits
  have meets : Meets docs (swaps c edits) := by
    intro change held
    obtain ⟨edit, _, rfl⟩ := List.mem_map.1 held
    exact held_is_the_document corpus edit.1
  have run := run_of_meets corpus.one apart meets
  have batch : IsCorpusOf (c.editBatch edits) ((swaps c edits).foldl replace docs) :=
    { one := oneRow_steps corpus.one _
      documents := index_follows_a_run documentEntry_keyed corpus.documents run
      postings := index_follows_a_run postingEntries_keyed corpus.postings run
      locatedKeyed := keyed_editBatch corpus.locatedKeyed _
      located := located_follows_all apart corpus.one corpus.locatedKeyed meets corpus.located
      scopesKeyed := keyed_editBatch corpus.scopesKeyed _
      scopes := scopes_follow apart corpus.one meets corpus.scopesKeyed corpus.scopes }
  have one := oneRow_edits corpus.one edits
  refine corpus_of_perm batch one (docs_perm batch.one one fun d => ?_)
  rw [the_last_edit_decides, after_distinct apart]
  simp only [swaps, List.mem_map, Prod.exists]
  refine or_congr (and_congr_right fun _ => ?_) ?_
  · constructor
    · exact fun unlike doc held => unlike _ ⟨_, doc, held, rfl⟩ rfl
    · rintro never _ ⟨e, doc, held, rfl⟩ rfl; exact never doc held
  · constructor
    · rintro ⟨_, ⟨e, doc, held, rfl⟩, after, shape⟩
      simp only at after shape
      subst after
      have en : d.entity = e := by rw [shape]
      rw [en]; exact ⟨held, shape⟩
    · rintro ⟨held, shape⟩
      exact ⟨_, ⟨_, _, held, rfl⟩, rfl, shape⟩

/-! ## Feeding a commit -/

variable {φ : Type}

/-- The documents a fresh indexing of `rows` would hold. -/
def docsOf (text : φ → List Nat) (rows : Image φ) : Docs :=
  rows.map fun r => ⟨r.entity, 0, 0, (r.scope, text r.fields)⟩

/-- `TextIndex::update`: a row that stands is upserted under the scope its
directory row names, a row that is gone drops its document. -/
def textEdit (text : φ → List Nat) (scope : Nat → Nat) (c : Change φ) : TextEdit :=
  (c.entity, c.after.map fun fields => (scope c.entity, text fields))

/-- `feed_indexes` for a text index. -/
def Corpus.feed (c : Corpus) (text : φ → List Nat) (scope : Nat → Nat)
    (changes : List (Change φ)) : Corpus :=
  c.editBatch ((retiredFirst changes).map (textEdit text scope))

theorem oneRow_docsOf {text : φ → List Nat} {rows : Image φ} (one : OneRow rows) :
    OneRow (docsOf text rows) :=
  List.Pairwise.map _ (fun _ _ unlike => unlike) one

theorem docs_follow (text : φ → List Nat) (scope : Nat → Nat) (rows : Image φ)
    (changes : List (Change φ)) :
    docsOf text (changes.foldl (stepRow scope) rows) =
      (changes.map (textEdit text scope)).foldl edited (docsOf text rows) := by
  induction changes generalizing rows with
  | nil => rfl
  | cons c rest ih =>
    have step : docsOf text (stepRow scope rows c) =
        edited (docsOf text rows) (textEdit text scope c) := by
      unfold edited replace stepRow textEdit docsOf
      cases c.after <;> simp [List.filter_map, Function.comp_def]
    simp only [List.foldl_cons, List.map_cons, ih, step]

/-- **A corpus fed a commit is the corpus of the committed rows.** -/
theorem a_commit_keeps_the_corpus {text : φ → List Nat} {c : Corpus} {old new : Image φ}
    (oneOld : OneRow old) (oneNew : OneRow new) (corpus : IsCorpusOf c (docsOf text old))
    {changes : List (Change φ)} (exact_ : Exact old new changes) :
    IsCorpusOf (c.feed text (scopeOf old new) changes) (docsOf text new) := by
  have fed := a_batch_keeps_the_corpus corpus
    ((retiredFirst changes).map (textEdit text (scopeOf old new)))
  rw [← docs_follow] at fed
  exact corpus_of_perm fed (oneRow_docsOf oneNew)
    ((feed_reaches_the_commit oneOld oneNew exact_).2.map _)

/-- The corpus a history of heads leaves, every commit fed as it lands. -/
def corpusAfter [DecidableEq φ] (text : φ → List Nat) (heads : List (Image φ)) :
    Corpus × Image φ :=
  heads.foldl (fun state new =>
    (state.1.feed text (scopeOf state.2 new) (changesOf state.2 new), new)) (.empty, [])

theorem empty_is_the_corpus_of_nothing : IsCorpusOf .empty [] :=
  ⟨List.Pairwise.nil, ⟨List.Pairwise.nil, by simp [Corpus.empty]⟩,
    ⟨List.Pairwise.nil, by simp [Corpus.empty]⟩, List.Pairwise.nil, by simp [Corpus.empty],
    List.Pairwise.nil, by simp [Corpus.empty]⟩

/-- **After any history of commits the corpus is the head's, indexed afresh.** -/
theorem every_history_keeps_the_corpus [DecidableEq φ] (text : φ → List Nat)
    {heads : List (Image φ)} (one : ∀ rows ∈ heads, OneRow rows) :
    IsCorpusOf (corpusAfter text heads).1 (docsOf text (corpusAfter text heads).2) := by
  suffices ∀ state : Corpus × Image φ, OneRow state.2 → IsCorpusOf state.1 (docsOf text state.2) →
      let last := heads.foldl (fun state new =>
        (state.1.feed text (scopeOf state.2 new) (changesOf state.2 new), new)) state
      IsCorpusOf last.1 (docsOf text last.2) from
    this (.empty, []) List.Pairwise.nil empty_is_the_corpus_of_nothing
  induction heads with
  | nil => exact fun _ _ corpus => corpus
  | cons new _ ih =>
    intro state oneOld corpus
    have oneNew := one new List.mem_cons_self
    exact ih (fun rows held => one rows (List.mem_cons_of_mem _ held)) _ oneNew
      (a_commit_keeps_the_corpus oneOld oneNew corpus (the_change_list_is_exact oneOld oneNew))

end TextCorpus
