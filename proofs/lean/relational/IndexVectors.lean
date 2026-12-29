import TextRanking

/-
One small home whose index and corpus are fed commit by commit, and what each
shortcut the feed or the ranking might take would get wrong.

Conformance: each row of `feedVector` is `[commit, kind, entity, cluster,
scope, value, first, second]`. Kind 0 deletes the entity; kind 1 writes its
number `value` and a text holding one word `first` times and another `second`
times, inserting the entity in `cluster` or moving it to `scope`. After each
commit `answerVector` lists, for entities 1 to 6, whether the ordered index
finds a value from 10 to 20; the tenant's document count, total length and
document frequencies of the two words; and each entity's length and
frequencies as a candidate, zeros where it is none. The tenant reads scope 1
whole, the even entities of scope 2, and nothing of scope 3.
crates/worth-home/tests/suite/index_vectors.rs replays the commits on a home
and recomputes BM25 from the listed statistics.

* `summaries_of_a_partly_visible_partition_leak`: scope summaries may answer
  only for a scope read whole.
* `an_unfed_scope_move_leaks`: a scope move that writes no text must still
  reach the corpus.
* `an_unretired_posting_answers_stale`: old terms must be retired.
* `merging_partition_rankings_misorders`: statistics are summed before
  scoring, not scores merged after.
-/

/- Assumptions & Code-Path Map
System guarantee: the listed answers are what the modelled feed and ranking
give (`feed_vector_conforms`).

Assumptions:
  A1 Those of IndexFeed.lean, TextCorpus.lean and TextRanking.lean.
  Reachability: the vector is a run of eight commits from an empty home.

Modeled Rust paths: crates/worth-relational/src/commit/feed.rs
  (`feed_indexes`), crates/worth-relational/src/commit/tx_scope.rs
  (`move_scope`), crates/worth-authz/src/ranking/corpus.rs (`edit_batch`),
  crates/worth-authz/src/ranking/score.rs (`rank`).

Unmodeled Rust paths: those of the three files above.

Rust witnesses:
  crates/worth-home/tests/suite/index_vectors.rs::indexes_and_rankings_follow_each_commit_as_the_lean_model_records
-/

namespace IndexVectors

open IndexFeed TextCorpus TextRanking

/-! ## One small home -/

/-- A row's indexed number and its text, over two terms. -/
structure Cell where
  value : Nat
  tokens : List Nat
  deriving DecidableEq

def words (first second : Nat) : List Nat := List.replicate first 1 ++ List.replicate second 2

/-- Reads scope 1 whole, scope 2 row by row with only even entities granted,
and scope 3 not at all. -/
def tenant : Audience where
  access scope := if scope = 1 then .whole else if scope = 2 then .perRow else .hidden
  allows entity scope := decide (scope = 1) || (decide (scope = 2) && decide (entity % 2 = 0))

theorem the_tenant_is_honest : Honest tenant := by
  constructor <;> intro scope <;> simp only [tenant] <;> split <;> simp_all <;> split <;> simp_all

/-- A writer's step: entity 0 in `kind` deletes; 1 writes the row, placing a
new entity in `cluster` and moving an old one whose scope changes to the
cluster of its new scope. -/
structure Op where
  kind : Nat
  entity : Nat
  cluster : Nat
  scope : Nat
  cell : Cell

def Op.run (rows : Image Cell) (op : Op) : Image Cell :=
  let others := rows.filter fun r => decide (r.entity ≠ op.entity)
  if op.kind = 0 then others
  else
    let cluster := match rows.find? fun r => decide (r.entity = op.entity) with
      | some old => if old.scope = op.scope then old.cluster else op.scope
      | none => op.cluster
    others ++ [⟨op.entity, cluster, op.scope, op.cell⟩]

structure Home where
  rows : Image Cell
  index : Tree (Nat × Nat) Unit
  corpus : Corpus

def Home.commit (h : Home) (ops : List Op) : Home :=
  let new := ops.foldl Op.run h.rows
  let changes := changesOf h.rows new
  { rows := new
    index := feedIndex (fun cell => ordered cell.value) h.index changes
    corpus := h.corpus.feed Cell.tokens (scopeOf h.rows new) changes }

def entities : List Nat := [1, 2, 3, 4, 5, 6]

/-- What one head answers: per entity whether the index finds a value from
10 to 20; the tenant's document count, total length and two document
frequencies; and per entity its candidate length and frequencies. -/
def Home.answers (h : Home) : List Nat :=
  let found := probe (fun value _ => decide (10 ≤ value) && decide (value ≤ 20)) h.index
  let s := seen h.corpus tenant [1, 2]
  (entities.map fun entity => if entity ∈ found then 1 else 0) ++
    [s.documents, s.total, s.frequency 1, s.frequency 2] ++
    entities.flatMap fun entity =>
      match s.candidates.find? fun c => decide (c.entity = entity) with
      | some c => c.length :: c.frequencies
      | none => [0, 0, 0]

def decode : List Nat → List (Nat × Op)
  | commit :: kind :: entity :: cluster :: scope :: value :: first :: second :: rest =>
    (commit, ⟨kind, entity, cluster, scope, ⟨value, words first second⟩⟩) :: decode rest
  | _ => []

def play (ops : List (Nat × Op)) (commits : List Nat) : List Nat :=
  (commits.foldl (fun (state : Home × List Nat) commit =>
    let home := state.1.commit ((ops.filter fun op => decide (op.1 = commit)).map Prod.snd)
    (home, state.2 ++ home.answers)) (⟨[], [], .empty⟩, [])).2

/-- `commit, kind, entity, cluster, scope, value, first term, second term`. -/
def feedVector : List Nat := [
  1, 1, 1, 1, 1, 10, 2, 0,
  1, 1, 2, 2, 2, 20, 1, 1,
  1, 1, 3, 2, 2, 20, 1, 0,
  1, 1, 4, 3, 3, 15, 5, 5,
  1, 1, 5, 2, 1, 12, 0, 3,
  2, 1, 5, 2, 2, 12, 0, 3,
  2, 1, 3, 2, 2, 20, 0, 4,
  3, 1, 2, 2, 1, 20, 1, 1,
  3, 1, 1, 1, 1, 30, 2, 0,
  4, 0, 4, 3, 3, 15, 5, 5,
  4, 1, 5, 2, 3, 12, 0, 3,
  5, 1, 6, 1, 1, 11, 0, 0,
  5, 1, 2, 1, 1, 9, 3, 1,
  6, 1, 1, 1, 2, 30, 2, 0,
  6, 1, 2, 1, 2, 13, 0, 2,
  7, 0, 6, 1, 1, 11, 0, 0,
  8, 1, 2, 2, 1, 14, 1, 2,
  8, 0, 1, 2, 2, 30, 2, 0]

/-- One head's answers per line. -/
def answerVector : List Nat := [
  1, 1, 1, 1, 1, 0, 3, 7, 2, 2, 2, 2, 0, 2, 1, 1, 0, 0, 0, 0, 0, 0, 3, 0, 3, 0, 0, 0,
  1, 1, 1, 1, 1, 0, 2, 4, 2, 1, 2, 2, 0, 2, 1, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
  0, 1, 1, 1, 1, 0, 2, 4, 2, 1, 2, 2, 0, 2, 1, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
  0, 1, 1, 0, 1, 0, 2, 4, 2, 1, 2, 2, 0, 2, 1, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
  0, 0, 1, 0, 1, 1, 3, 6, 2, 1, 2, 2, 0, 4, 3, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
  0, 1, 1, 0, 1, 1, 2, 2, 0, 1, 0, 0, 0, 2, 0, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
  0, 1, 1, 0, 1, 0, 1, 2, 0, 1, 0, 0, 0, 2, 0, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
  0, 1, 1, 0, 1, 0, 1, 3, 1, 1, 0, 0, 0, 3, 1, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]

/-- **The vector is what the fed index and corpus answer**, commit by commit. -/
theorem feed_vector_conforms :
    play (decode feedVector) [1, 2, 3, 4, 5, 6, 7, 8] = answerVector := by decide +kernel

/-! ## What a corpus may not do -/

/-- A score that, like BM25, weighs a term less the more documents hold it. -/
def rarity : Score := fun _ _ held _ frequencies =>
  ((held.zip frequencies).map fun x => (10 - x.1 : Int) * x.2).sum

def indexed (edits : List TextEdit) : Corpus := Corpus.empty.editBatch edits

/-- Answering a partly visible partition from its summaries lets a hidden
document decide which visible one comes first. -/
theorem summaries_of_a_partly_visible_partition_leak :
    let shown : List TextEdit := [(2, some (2, [1])), (4, some (2, [2]))]
    let left := indexed shown
    let right := indexed (shown ++ [(3, some (2, [1]))])
    let careless := fun c : Corpus => (top rarity [1, 2] 1 (wholePartition c [1, 2] 2)).map Prod.fst
    rank rarity left tenant [1, 2] 1 = rank rarity right tenant [1, 2] 1 ∧
      careless left = [2] ∧ careless right = [4] := by decide +kernel

/-- A scope move inside a cluster writes no row. Fed only the written rows,
the corpus goes on ranking the document for the audience it left. -/
theorem an_unfed_scope_move_leaks :
    let old : Image Cell := [⟨2, 7, 1, ⟨0, [1]⟩⟩]
    let new : Image Cell := [⟨2, 7, 3, ⟨0, [1]⟩⟩]
    let c := indexed [(2, some (1, [1]))]
    visible tenant (docsOf Cell.tokens new) = [] ∧ written old new = [] ∧
      (rank rarity (c.feed Cell.tokens (scopeOf old new) (written old new)) tenant [1] 5).length = 1 ∧
      rank rarity (c.feed Cell.tokens (scopeOf old new) (changesOf old new)) tenant [1] 5 = [] := by
  decide +kernel

/-- Posting the new terms without retiring the old ones leaves a document
answering for words it no longer holds. -/
theorem an_unretired_posting_answers_stale :
    let c := indexed [(2, some (1, [1]))]
    let posted := { c.editBatch [(2, some (1, [2]))] with
      postings := IndexFeed.editBatch c.postings
        ((postingEntries (1, [2])).map fun entry => .put (entry.1, 2) entry.2) }
    (rank rarity posted tenant [1] 5).length = 1 ∧
      rank rarity (c.editBatch [(2, some (1, [2]))]) tenant [1] 5 = [] := by decide +kernel

/-- Ranking each partition by its own statistics and merging the lists
orders rows differently from one ranking over all that is visible. -/
theorem merging_partition_rankings_misorders :
    let c := indexed [(2, some (1, [1])), (4, some (2, [2])), (6, some (2, [2])), (8, some (2, [1])),
      (10, some (2, [1]))]
    let apart := sorted (top rarity [1, 2] 5 (wholePartition c [1, 2] 1) ++
      top rarity [1, 2] 5 (visibleRows c tenant.allows [1, 2] 2))
    (apart.map Prod.fst).head? = some 2 ∧
      ((rank rarity c tenant [1, 2] 5).map Prod.fst).head? = some 4 := by decide +kernel

end IndexVectors
