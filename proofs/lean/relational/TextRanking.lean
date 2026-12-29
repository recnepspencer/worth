import TextCorpus

/-
Ranking over the maintained corpus, for an audience that sees part of it.

A ranking adds up statistics scope by scope. A scope the audience reads whole
answers from tree summaries and the postings of the query's terms; a scope it
reads in part has each document decided and only the visible ones counted; a
hidden scope contributes nothing. The score is any function of the summed
statistics and the row's own frequencies, as BM25 is.

* `whole_is_a_scan`, `rows_are_a_scan`: both ways of reading a scope give
  what scanning its visible documents gives.
* `seen_is_a_scan`: so document count, total length, document frequencies and
  candidates are those of one scan over all the visible documents.
* `a_ranking_is_a_scan`: after any history, a ranking over the maintained
  corpus is the one a scan of the head's visible rows gives, order and cut
  included.
* `hidden_rows_never_move_a_ranking`: two histories whose heads show the
  audience the same rows rank them alike, whatever else either home holds or
  ever held.
-/

/- Assumptions & Code-Path Map
System guarantee: a ranking is a function of the visible rows alone
(`a_ranking_is_a_scan`, `hidden_rows_never_move_a_ranking`).

Assumptions:
  A1 The corpus is the head's: TextCorpus.lean.
  A2 A scope read whole hides no row of it, and a hidden scope shows none:
     `Honest`. `Disclosure::partition_access`
     (crates/worth-authz/src/disclosure/engine.rs) answers from
     crates/worth-authz/src/rebac/access.rs; that it agrees with deciding
     each row is tested over random grants and denies by
     courts/dst-court/tests/suite/index_corpus_dst.rs.
  A3 A score is a function of the numbers `Score` takes, and scores are
     totally ordered: `CanonicalF64`
     (crates/worth-value/src/scalar/float.rs).
  A4 Query terms are distinct: `rank` (crates/worth-authz/src/ranking/score.rs)
     counts a repeated term once. The theorems hold for any list.
  Reachability: `the_tenant_is_honest` (IndexVectors.lean) is an audience with
  a whole, a partly visible and a hidden scope.

Modeled Rust paths: crates/worth-authz/src/ranking/score.rs (`rank`,
  `fold_whole_partition`, `fold_visible_rows`, `fold_document`,
  `VisibleCorpus::top`).

Unmodeled Rust paths: BM25's arithmetic, which the tests recompute; the time
  a ranking takes, which grows with hidden scopes; refusing a limit of zero.

Rust witnesses:
  courts/dst-court/tests/suite/index_corpus_dst.rs::index_corpus_dst
-/

namespace TextRanking

open IndexFeed TextCorpus

/-! ## What an audience sees of a partition -/

inductive Access where
  | whole
  | perRow
  | hidden
  deriving DecidableEq

/-- `Disclosure::partition_access` and `Disclosure::allows`. -/
structure Audience where
  access : Nat → Access
  allows : (entity scope : Nat) → Bool

/-- A partition read whole holds no row the audience may not see, and a
hidden one none it may. -/
structure Honest (a : Audience) : Prop where
  whole : ∀ scope, a.access scope = .whole → ∀ entity, a.allows entity scope = true
  hidden : ∀ scope, a.access scope = .hidden → ∀ entity, a.allows entity scope = false

/-- One scored row before it has a score: its length, and its frequency of
each query term. -/
structure Candidate where
  entity : Nat
  length : Nat
  frequencies : List Nat
  deriving DecidableEq

/-- `VisibleCorpus`: the statistics and candidates of what is seen. -/
structure Seen where
  documents : Nat
  total : Nat
  /-- Documents holding a term. -/
  frequency : Nat → Nat
  candidates : List Candidate

abbrev DocumentEntry := (Nat × Nat) × List Nat
abbrev PostingEntry := ((Nat × Nat) × Nat) × Nat

/-- `fold_whole_partition`: range summaries, and the postings of the query. -/
def wholePartition (c : Corpus) (query : List Nat) (scope : Nat) : Seen :=
  let mine := c.documents.filter fun x : DocumentEntry => decide (x.1.1 = scope)
  let posted := c.postings.filter fun x : PostingEntry =>
    decide (x.1.1.1 = scope) && decide (x.1.1.2 ∈ query)
  { documents := mine.length
    total := (mine.map fun x => x.2.length).sum
    frequency := fun term => (c.postings.filter fun x : PostingEntry =>
      decide (x.1.1.1 = scope) && decide (x.1.1.2 = term)).length
    candidates := (terms (posted.map fun x => x.1.2)).map fun entity =>
      ⟨entity, ((get c.documents (scope, entity)).map List.length).getD 0,
        query.map fun term => (get c.postings ((scope, term), entity)).getD 0⟩ }

/-- `fold_visible_rows`: each document decided, the visible ones folded. -/
def visibleRows (c : Corpus) (allows : Nat → Nat → Bool) (query : List Nat) (scope : Nat) : Seen :=
  let mine := c.documents.filter fun x : DocumentEntry =>
    decide (x.1.1 = scope) && allows x.1.2 scope
  { documents := mine.length
    total := (mine.map fun x => x.2.length).sum
    frequency := fun term => mine.countP fun x => decide (term ∈ x.2)
    candidates := (mine.filter fun x => query.any fun term => decide (term ∈ x.2)).map fun x =>
      ⟨x.1.2, x.2.length, query.map fun term => x.2.count term⟩ }

def partition (c : Corpus) (a : Audience) (query : List Nat) (scope : Nat) : Seen :=
  match a.access scope with
  | .whole => wholePartition c query scope
  | .perRow => visibleRows c a.allows query scope
  | .hidden => ⟨0, 0, fun _ => 0, []⟩

/-- One set of statistics over every partition. -/
def gather (parts : List Seen) : Seen where
  documents := (parts.map Seen.documents).sum
  total := (parts.map Seen.total).sum
  frequency term := (parts.map fun part => part.frequency term).sum
  candidates := parts.flatMap Seen.candidates

/-- `ScopedCorpus::rank`, as far as the statistics. -/
def seen (c : Corpus) (a : Audience) (query : List Nat) : Seen :=
  gather ((c.scopes.map Prod.fst).map (partition c a query))

/-- BM25 of one row, as an ordered number: document count, total length and
document frequencies, then the row's own length and frequencies. -/
abbrev Score := Nat → Nat → List Nat → Nat → List Nat → Int

/-- Higher scores first, equal ones by entity. -/
def ahead (x y : Nat × Int) : Bool := decide (y.2 < x.2) || (decide (x.2 = y.2) && decide (x.1 ≤ y.1))

def place (x : Nat × Int) : List (Nat × Int) → List (Nat × Int)
  | [] => [x]
  | y :: rest => if ahead x y then x :: y :: rest else y :: place x rest

def sorted : List (Nat × Int) → List (Nat × Int)
  | [] => []
  | x :: rest => place x (sorted rest)

/-- `VisibleCorpus::top`. -/
def top (score : Score) (query : List Nat) (limit : Nat) (s : Seen) : List (Nat × Int) :=
  if s.documents = 0 ∨ s.total = 0 then []
  else (sorted (s.candidates.map fun c => (c.entity,
    score s.documents s.total (query.map s.frequency) c.length c.frequencies))).take limit

def rank (score : Score) (c : Corpus) (a : Audience) (query : List Nat) (limit : Nat) :
    List (Nat × Int) := top score query limit (seen c a query)

/-! ## The same statistics from a scan -/

def candidateOf (query : List Nat) (d : Row Text) : Candidate :=
  ⟨d.entity, d.fields.2.length, query.map fun term => d.fields.2.count term⟩

def matching (query : List Nat) (d : Row Text) : Bool :=
  query.any fun term => decide (term ∈ d.fields.2)

/-- Statistics folded from documents, read one by one. -/
def scan (query : List Nat) (docs : Docs) : Seen where
  documents := docs.length
  total := (docs.map fun d => d.fields.2.length).sum
  frequency term := docs.countP fun d => decide (term ∈ d.fields.2)
  candidates := (docs.filter (matching query)).map (candidateOf query)

/-- What an audience may see of the documents. -/
def visible (a : Audience) (docs : Docs) : Docs := docs.filter fun d => a.allows d.entity d.fields.1

/-- Alike up to the order candidates are found in. -/
structure Alike (x y : Seen) : Prop where
  documents : x.documents = y.documents
  total : x.total = y.total
  frequency : ∀ term, x.frequency term = y.frequency term
  candidates : x.candidates.Perm y.candidates

theorem scan_perm {query : List Nat} {xs ys : Docs} (same : xs.Perm ys) :
    Alike (scan query xs) (scan query ys) where
  documents := same.length_eq
  total := (same.map _).sum_nat
  frequency _ := same.countP_eq _
  candidates := (same.filter _).map _

section Partitions
variable {c : Corpus} {docs : Docs}

def toDocument (d : Row Text) : DocumentEntry := ((d.fields.1, d.entity), d.fields.2)

theorem docs_nodup_map {β : Type} {f : Row Text → β} {xs : Docs} (one : OneRow xs)
    (named : ∀ a b, f a = f b → a.entity = b.entity) : (xs.map f).Nodup :=
  List.Pairwise.map f (fun a b unlike same => unlike (named a b same)) one

/-- The document entries a filter keeps are the documents it keeps. -/
theorem documents_kept (corpus : IsCorpusOf c docs) (keep : DocumentEntry → Bool) :
    (c.documents.filter keep).Perm ((docs.filter (keep ∘ toDocument)).map toDocument) := by
  refine perm_of_entries (List.Pairwise.filter _ (keyed_nodup corpus.documents.keyed)) ?_ ?_
  · refine docs_nodup_map (List.Pairwise.filter _ corpus.one) fun a b same => ?_
    exact congrArg (fun x : DocumentEntry => x.1.2) same
  · rintro ⟨⟨scope, entity⟩, tokens⟩
    simp only [List.mem_filter, corpus.documents.exact_, documentEntry, List.mem_singleton,
      List.mem_map, toDocument, Prod.mk.injEq, Function.comp_apply]
    constructor
    · rintro ⟨⟨d, hd, rfl, rfl, rfl⟩, kept⟩
      exact ⟨d, ⟨hd, kept⟩, ⟨rfl, rfl⟩, rfl⟩
    · rintro ⟨d, ⟨hd, kept⟩, ⟨rfl, rfl⟩, rfl⟩
      exact ⟨⟨d, hd, rfl, rfl, rfl⟩, kept⟩

theorem mem_postings (corpus : IsCorpusOf c docs) {scope term entity count : Nat} :
    (((scope, term), entity), count) ∈ c.postings ↔ ∃ d ∈ docs, d.entity = entity ∧
      d.fields.1 = scope ∧ term ∈ d.fields.2 ∧ d.fields.2.count term = count := by
  rw [corpus.postings.exact_]
  refine exists_congr fun d => and_congr_right fun _ => and_congr_right fun _ => ?_
  simp only [postingEntries, List.mem_map, mem_terms, Prod.mk.injEq]
  constructor
  · rintro ⟨t, held, ⟨rfl, rfl⟩, rfl⟩; exact ⟨rfl, held, rfl⟩
  · rintro ⟨rfl, held, rfl⟩; exact ⟨term, held, ⟨rfl, rfl⟩, rfl⟩

/-- A term's postings in a partition are the documents there that hold it. -/
theorem postings_kept (corpus : IsCorpusOf c docs) (scope term : Nat) :
    (c.postings.filter fun x : PostingEntry =>
      decide (x.1.1.1 = scope) && decide (x.1.1.2 = term)).length =
      (docs.filter (inScope scope)).countP fun d => decide (term ∈ d.fields.2) := by
  rw [List.countP_eq_length_filter]
  let post : Row Text → PostingEntry := fun d =>
    (((scope, term), d.entity), d.fields.2.count term)
  rw [← List.length_map (f := post)]
  refine (perm_of_entries (List.Pairwise.filter _ (keyed_nodup corpus.postings.keyed)) ?_ ?_).length_eq
  · refine docs_nodup_map (List.Pairwise.filter _ (List.Pairwise.filter _ corpus.one))
      fun a b same => ?_
    exact congrArg (fun x : PostingEntry => x.1.2) same
  · rintro ⟨⟨⟨s, t⟩, entity⟩, count⟩
    simp only [List.mem_filter, mem_postings corpus, List.mem_map, post, Prod.mk.injEq, inScope,
      Bool.and_eq_true, decide_eq_true_eq]
    constructor
    · rintro ⟨⟨d, hd, rfl, rfl, held, rfl⟩, rfl, rfl⟩
      exact ⟨d, ⟨⟨hd, rfl⟩, held⟩, ⟨⟨rfl, rfl⟩, rfl⟩, rfl⟩
    · rintro ⟨d, ⟨⟨hd, rfl⟩, held⟩, ⟨⟨rfl, rfl⟩, rfl⟩, rfl⟩
      exact ⟨⟨d, hd, rfl, rfl, held, rfl⟩, rfl, rfl⟩

theorem whole_is_a_scan (corpus : IsCorpusOf c docs) (query : List Nat) (scope : Nat) :
    Alike (wholePartition c query scope) (scan query (docs.filter (inScope scope))) := by
  have mine := documents_kept corpus fun x => decide (x.1.1 = scope)
  have filters : (docs.filter ((fun x : DocumentEntry => decide (x.1.1 = scope)) ∘ toDocument)) =
      docs.filter (inScope scope) := List.filter_congr fun _ _ => rfl
  rw [filters] at mine
  constructor
  · simpa [wholePartition, scan] using mine.length_eq
  · have := (mine.map fun x : DocumentEntry => x.2.length).sum_nat
    simpa [wholePartition, scan, List.map_map, Function.comp_def, toDocument] using this
  · exact postings_kept corpus scope
  · simp only [wholePartition, scan]
    have nodup : ∀ {β : Type} {f : Nat → β} {xs : List Nat}, (∀ a b, f a = f b → a = b) →
        xs.Nodup → (xs.map f).Nodup := fun inj h =>
      List.Pairwise.map _ (fun a b unlike same => unlike (inj a b same)) h
    refine perm_of_entries (nodup (fun a b same => congrArg Candidate.entity same) (terms_nodup _))
      (docs_nodup_map (List.Pairwise.filter _ (List.Pairwise.filter _ corpus.one))
        fun a b same => congrArg Candidate.entity same) fun candidate => ?_
    have built : ∀ d ∈ docs, d.fields.1 = scope →
        (⟨d.entity, ((get c.documents (scope, d.entity)).map List.length).getD 0,
          query.map fun term => (get c.postings ((scope, term), d.entity)).getD 0⟩ : Candidate) =
        candidateOf query d := by
      intro d hd at_
      have stored : get c.documents (scope, d.entity) = some d.fields.2 :=
        (get_eq_some corpus.documents.keyed).2 ((corpus.documents.exact_ _ _ _).2
          ⟨d, hd, rfl, by simp [documentEntry, at_]⟩)
      have counts : ∀ term, (get c.postings ((scope, term), d.entity)).getD 0 =
          d.fields.2.count term := by
        intro term
        by_cases held : term ∈ d.fields.2
        · rw [(get_eq_some corpus.postings.keyed).2
            ((mem_postings corpus).2 ⟨d, hd, rfl, at_, held, rfl⟩)]
          rfl
        · have none : get c.postings ((scope, term), d.entity) = none := by
            refine get_eq_none.2 fun count posted => held ?_
            obtain ⟨e, he, same, _, holds, _⟩ := (mem_postings corpus).1 posted
            exact one_row corpus.one he hd same ▸ holds
          rw [none, List.count_eq_zero_of_not_mem held]; rfl
      simp [candidateOf, stored, counts]
    simp only [List.mem_map, mem_terms, List.mem_filter, Prod.exists, Bool.and_eq_true,
      decide_eq_true_eq, matching, List.any_eq_true, inScope]
    constructor
    · rintro ⟨entity, ⟨s, t, e, count, ⟨posted, rfl, asked⟩, rfl⟩, rfl⟩
      obtain ⟨d, hd, rfl, at_, held, _⟩ := (mem_postings corpus).1 posted
      exact ⟨d, ⟨⟨hd, at_⟩, t, asked, held⟩, (built d hd at_).symm⟩
    · rintro ⟨d, ⟨⟨hd, at_⟩, term, asked, held⟩, rfl⟩
      exact ⟨d.entity, ⟨scope, term, d.entity, _,
        ⟨(mem_postings corpus).2 ⟨d, hd, rfl, at_, held, rfl⟩, rfl, asked⟩, rfl⟩, built d hd at_⟩

theorem rows_are_a_scan (corpus : IsCorpusOf c docs) (allows : Nat → Nat → Bool)
    (query : List Nat) (scope : Nat) :
    Alike (visibleRows c allows query scope)
      (scan query ((docs.filter fun d => allows d.entity d.fields.1).filter (inScope scope))) := by
  have mine := documents_kept corpus fun x => decide (x.1.1 = scope) && allows x.1.2 scope
  have filters : (docs.filter ((fun x : DocumentEntry =>
      decide (x.1.1 = scope) && allows x.1.2 scope) ∘ toDocument)) =
      (docs.filter fun d => allows d.entity d.fields.1).filter (inScope scope) := by
    rw [List.filter_filter]
    refine List.filter_congr fun d _ => ?_
    by_cases at_ : d.fields.1 = scope <;> simp [toDocument, inScope, at_]
  rw [filters] at mine
  constructor
  · simpa [visibleRows, scan] using mine.length_eq
  · have := (mine.map fun x : DocumentEntry => x.2.length).sum_nat
    simpa [visibleRows, scan, List.map_map, Function.comp_def, toDocument] using this
  · intro term
    have := mine.countP_eq fun x : DocumentEntry => decide (term ∈ x.2)
    rw [List.countP_map] at this
    exact this
  · have := (mine.filter fun x : DocumentEntry => query.any fun term => decide (term ∈ x.2)).map
      fun x : DocumentEntry =>
        (⟨x.1.2, x.2.length, query.map fun term => x.2.count term⟩ : Candidate)
    rw [List.filter_map, List.map_map] at this
    exact this

theorem partition_is_a_scan (corpus : IsCorpusOf c docs) {a : Audience} (honest : Honest a)
    (query : List Nat) (scope : Nat) :
    Alike (partition c a query scope) (scan query ((visible a docs).filter (inScope scope))) := by
  unfold partition
  split
  · rename_i whole
    have all : (visible a docs).filter (inScope scope) = docs.filter (inScope scope) := by
      unfold visible
      rw [List.filter_filter]
      refine List.filter_congr fun d _ => ?_
      by_cases at_ : d.fields.1 = scope <;> simp [inScope, at_, honest.whole scope whole]
    rw [all]
    exact whole_is_a_scan corpus query scope
  · exact rows_are_a_scan corpus a.allows query scope
  · rename_i hidden
    have none : (visible a docs).filter (inScope scope) = [] := by
      refine List.filter_eq_nil_iff.2 fun d hd => ?_
      have allowed := (List.mem_filter.1 hd).2
      intro at_
      simp only [inScope, decide_eq_true_eq] at at_
      rw [at_, honest.hidden scope hidden] at allowed
      cases allowed
    rw [none]
    exact ⟨rfl, rfl, fun _ => rfl, List.Perm.refl _⟩

theorem gather_alike {α : Type} {f g : α → Seen} {xs : List α} (same : ∀ x ∈ xs, Alike (f x) (g x)) :
    Alike (gather (xs.map f)) (gather (xs.map g)) := by
  induction xs with
  | nil => exact ⟨rfl, rfl, fun _ => rfl, List.Perm.refl _⟩
  | cons x rest ih =>
    have now := same x List.mem_cons_self
    have later := ih fun y hy => same y (List.mem_cons_of_mem _ hy)
    constructor
    · simp only [gather, List.map_cons, List.sum_cons, now.documents]
      exact congrArg _ later.documents
    · simp only [gather, List.map_cons, List.sum_cons, now.total]
      exact congrArg _ later.total
    · intro term
      simp only [gather, List.map_cons, List.sum_cons, now.frequency]
      exact congrArg _ (later.frequency term)
    · simp only [gather, List.map_cons, List.flatMap_cons]
      exact now.candidates.append later.candidates

/-- Partitions are disjoint, so their statistics add up to one scan's. -/
theorem gather_scans (query : List Nat) (parts : List Docs) :
    Alike (gather (parts.map (scan query))) (scan query parts.flatten) := by
  induction parts with
  | nil => exact ⟨rfl, rfl, fun _ => rfl, List.Perm.refl _⟩
  | cons part rest ih =>
    have a := ih.documents; have b := ih.total; have d := ih.frequency; have e := ih.candidates
    simp only [gather, scan] at a b d e
    constructor
    · simp [gather, scan] at a ⊢; omega
    · simp [gather, scan] at b ⊢; omega
    · intro term
      have := d term
      simp [gather, scan] at this ⊢; omega
    · simp only [gather, scan, List.map_cons, List.flatMap_cons, List.flatten_cons,
        List.filter_append, List.map_append]
      exact (List.Perm.refl _).append e

theorem Alike.trans {x y z : Seen} (h : Alike x y) (k : Alike y z) : Alike x z :=
  ⟨h.documents.trans k.documents, h.total.trans k.total,
    fun term => (h.frequency term).trans (k.frequency term), h.candidates.trans k.candidates⟩

/-- Every document lies in exactly one listed scope. -/
theorem scopes_cover (corpus : IsCorpusOf c docs) (a : Audience) :
    ((c.scopes.map Prod.fst).map fun scope => (visible a docs).filter (inScope scope)).flatten.Perm
      (visible a docs) := by
  have one : OneRow (visible a docs) := List.Pairwise.filter _ corpus.one
  have nodup : ∀ {xs : Docs}, OneRow xs → xs.Nodup := fun h =>
    List.Pairwise.imp (fun unlike same => unlike (congrArg Row.entity same)) h
  refine perm_of_entries ?_ (nodup one) fun d => ?_
  · rw [← List.flatMap_def]
    refine List.pairwise_flatMap.2 ⟨fun scope _ => List.Pairwise.filter _ (nodup one), ?_⟩
    refine List.Pairwise.map _ ?_ corpus.scopesKeyed
    intro x y unlike d hd e he same
    subst same
    simp only [List.mem_filter, inScope, decide_eq_true_eq] at hd he
    exact unlike (hd.2.symm.trans he.2)
  · simp only [List.mem_flatten, List.mem_map, Prod.exists]
    constructor
    · rintro ⟨_, ⟨_, _, rfl⟩, held⟩
      exact (List.mem_filter.1 held).1
    · intro held
      have inDocs := (List.mem_filter.1 held).1
      have some_ : 0 < docs.countP (inScope d.fields.1) :=
        List.countP_pos_iff.2 ⟨d, inDocs, by simp [inScope]⟩
      exact ⟨_, ⟨d.fields.1, ⟨d.fields.1, _, (corpus.scopes _ _).2 ⟨rfl, some_⟩, rfl⟩, rfl⟩,
        List.mem_filter.2 ⟨held, by simp [inScope]⟩⟩

/-- **The statistics a ranking uses are those of the visible rows alone**,
whichever partitions its summaries answered for. -/
theorem seen_is_a_scan (corpus : IsCorpusOf c docs) {a : Audience} (honest : Honest a)
    (query : List Nat) : Alike (seen c a query) (scan query (visible a docs)) := by
  refine (gather_alike fun scope _ => partition_is_a_scan corpus honest query scope).trans ?_
  have := gather_scans query
    ((c.scopes.map Prod.fst).map fun scope => (visible a docs).filter (inScope scope))
  rw [List.map_map] at this
  exact this.trans (scan_perm (scopes_cover corpus a))

end Partitions

/-! ## Rankings -/

theorem ahead_trans (x y z : Nat × Int) (h : ahead x y = true) (k : ahead y z = true) :
    ahead x z = true := by
  simp only [ahead, Bool.or_eq_true, Bool.and_eq_true, decide_eq_true_eq] at *
  omega

theorem ahead_total (x y : Nat × Int) : (ahead x y || ahead y x) = true := by
  simp only [ahead, Bool.or_eq_true, Bool.and_eq_true, decide_eq_true_eq]
  omega

theorem ahead_antisymm {x y : Nat × Int} (h : ahead x y = true) (k : ahead y x = true) : x = y := by
  simp only [ahead, Bool.or_eq_true, Bool.and_eq_true, decide_eq_true_eq] at *
  exact Prod.ext (by omega) (by omega)

theorem place_perm (x : Nat × Int) (xs : List (Nat × Int)) : (place x xs).Perm (x :: xs) := by
  induction xs with
  | nil => exact List.Perm.refl _
  | cons y rest ih =>
    unfold place
    split
    · exact List.Perm.refl _
    · exact (ih.cons y).trans (List.Perm.swap x y rest)

theorem sorted_perm (xs : List (Nat × Int)) : (sorted xs).Perm xs := by
  induction xs with
  | nil => exact List.Perm.refl _
  | cons x rest ih => exact (place_perm x _).trans (ih.cons x)

theorem sorted_pairwise (xs : List (Nat × Int)) :
    (sorted xs).Pairwise fun a b => ahead a b = true := by
  induction xs with
  | nil => exact List.Pairwise.nil
  | cons x rest ih =>
    suffices ∀ ys : List (Nat × Int), ys.Pairwise (fun a b => ahead a b = true) →
        (place x ys).Pairwise fun a b => ahead a b = true from this _ ih
    intro ys
    induction ys with
    | nil => intro _; simp [place]
    | cons y others ih =>
      intro ordered
      have ⟨first, later⟩ := List.pairwise_cons.1 ordered
      unfold place
      split
      · rename_i before
        refine List.pairwise_cons.2 ⟨fun z hz => ?_, ordered⟩
        rcases List.mem_cons.1 hz with rfl | hz
        · exact before
        · exact ahead_trans _ _ _ before (first z hz)
      · rename_i behind
        refine List.pairwise_cons.2 ⟨fun z hz => ?_, ih later⟩
        rcases List.mem_cons.1 ((place_perm x others).mem_iff.1 hz) with rfl | hz
        · exact (Bool.or_eq_true_iff.1 (ahead_total y z)).resolve_right behind
        · exact first z hz

/-- A ranking depends on its statistics, not on the order rows were met. -/
theorem top_alike (score : Score) (query : List Nat) (limit : Nat) {x y : Seen} (same : Alike x y) :
    top score query limit x = top score query limit y := by
  have frequencies : query.map x.frequency = query.map y.frequency :=
    List.map_congr_left fun term _ => same.frequency term
  unfold top
  rw [same.documents, same.total, frequencies]
  split
  · rfl
  · refine congrArg (List.take limit) (List.Perm.eq_of_pairwise
      (le := fun a b => ahead a b = true) (fun a b _ _ => ahead_antisymm)
      (sorted_pairwise _) (sorted_pairwise _) ?_)
    exact ((sorted_perm _).trans (same.candidates.map _)).trans (sorted_perm _).symm

/-- **A ranking over the maintained corpus is the ranking a fresh scan of
the visible rows gives**, whatever the score. -/
theorem a_ranking_is_a_scan {φ : Type} [DecidableEq φ] (text : φ → List Nat)
    {heads : List (Image φ)} (one : ∀ rows ∈ heads, OneRow rows) {a : Audience} (honest : Honest a)
    (score : Score) (query : List Nat) (limit : Nat) :
    let head := corpusAfter text heads
    rank score head.1 a query limit =
      top score query limit (scan query (visible a (docsOf text head.2))) :=
  top_alike score query limit (seen_is_a_scan (every_history_keeps_the_corpus text one) honest query)

/-- **Hidden rows never move a ranking**: two histories whose heads show the
audience the same rows rank, score and cut them alike, whatever else either
home holds or held. -/
theorem hidden_rows_never_move_a_ranking {φ : Type} [DecidableEq φ] (text : φ → List Nat)
    {left right : List (Image φ)} (oneLeft : ∀ rows ∈ left, OneRow rows)
    (oneRight : ∀ rows ∈ right, OneRow rows) {a : Audience} (honest : Honest a)
    (twins : (visible a (docsOf text (corpusAfter text left).2)).Perm
      (visible a (docsOf text (corpusAfter text right).2)))
    (score : Score) (query : List Nat) (limit : Nat) :
    rank score (corpusAfter text left).1 a query limit =
      rank score (corpusAfter text right).1 a query limit := by
  have l := a_ranking_is_a_scan text oneLeft honest score query limit
  have r := a_ranking_is_a_scan text oneRight honest score query limit
  simp only at l r
  rw [l, r]
  exact top_alike score query limit (scan_perm twins)

end TextRanking
