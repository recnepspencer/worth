/- Assumptions & Code-Path Map
System guarantees: discovered_edges_acyclic_and_terminating bounds retries
by the initial finite set of missing pairs. discovered_footprint_settlement_equals_fresh
compares the observed reader with a fresh probe after an intervening move.
Modeled Rust paths in crates/worth-relational/src:
* crates/worth-relational/src/derived/wave/dag/honesty.rs Discoveries::record adds a previously unseen
  pair only under strict rank (unguarded mutant). crates/worth-relational/src/commit/settle/dag.rs
  Publication::drain retries on new edges. Environment supplies distinct
  roots ranked in one partition and terminating callbacks. The step
  measure is discoveries, not ordinary DAG releases or hydration.
* crates/worth-relational/src/schema/producer_reads/rank.rs DerivedReads::read_partition records the
  second region even on a miss (lost-empty mutant). crates/worth-relational/src/commit/settle/reads.rs
  fence_reads and crates/worth-relational/src/commit/fence.rs admit_prepared reject intervening changes.
  A concurrent edit is represented by its serialized effect. Compatible
  reopen reads the saved output without running a producer.
* reachable and vector use the interval trace in
  crates/worth-query-host/tests/suite/settlement_indexes/footprint/discovery.rs.
Unmodeled: physical index traversal, persistence codecs, authorization,
worker scheduling and other causes of commit refusal.

Rust witnesses:
  crates/worth-query-host/tests/suite/settlement_indexes/footprint/discovery.rs::discovered_footprint_settlement_equals_fresh
-/
namespace Discovery
abbrev Edge := Nat × Nat
def allowed (e : Edge) := decide (e.1 < e.2)
def Ordered (graph : List Edge) := ∀ e ∈ graph, e.1 < e.2

-- The remaining list enumerates the pairs that have not yet been added.
inductive Learn : List Edge → List Edge → Nat → List Edge → Prop where
  | stop (g todo) : Learn g todo 0 g
  | add {g todo e n final} : e ∈ todo → allowed e = true →
      Learn (e :: g) (todo.erase e) n final → Learn g todo (n+1) final

theorem discovered_edges_acyclic_and_terminating (g todo final : List Edge) (n : Nat)
    (ordered : Ordered g) (run : Learn g todo n final) :
    n ≤ todo.length ∧ ∀ a b, Relation.TransGen (fun x y => (x,y) ∈ final) a b → a < b := by
  have progress : n ≤ todo.length ∧ Ordered final := by
    induction run with
    | stop => exact ⟨Nat.zero_le _, ordered⟩
    | @add g todo e n final mem ok _ ih =>
      have strict : e.1 < e.2 := of_decide_eq_true ok
      have next : Ordered (e :: g) := by
        intro v hv
        rcases List.mem_cons.mp hv with rfl | h
        · exact strict
        · exact ordered v h
      obtain ⟨bound, valid⟩ := ih next
      rw [List.length_erase_of_mem mem] at bound
      have pos := List.length_pos_of_mem mem
      exact ⟨by omega, valid⟩
  refine ⟨progress.1, ?_⟩
  intro a b path
  induction path with
  | single h => exact progress.2 _ h
  | tail _ h ih => exact Nat.lt_trans ih (progress.2 _ h)

structure Result where
  value : Nat
  watched : Bool

-- A rank-three reader sums two intervals. The first writer publishes
-- after the speculative read. The second interval can remain empty.
def fresh (base first : Nat) (second : Option Nat) :=
  base + first + second.getD 0

def retry (base first : Nat) (second : Option Nat) : Result :=
  if allowed (1,3) then ⟨base + (first + second.getD 0), true⟩ else ⟨base, false⟩

def settle (base first : Nat) (before after : Option Nat) : Result :=
  let r := retry base first before
  if r.watched && before != after then retry base first after else r

-- A preview includes a one-unit edit. A changed predicate fences
-- that preview, so only the competing move remains on the head.
def publish (base first : Nat) (before after : Option Nat) :=
  if before == after then retry (base + 1) first before
  else settle base first before after

def reopen (stored : Result) : Nat × Nat := (stored.value, 0)

theorem discovered_footprint_settlement_equals_fresh
    (base first : Nat) (before after : Option Nat) :
    (settle base first before after).value = fresh base first after ∧
    (settle base first before after).watched = true ∧
    reopen (publish base first before after) =
      (fresh (if before = after then base + 1 else base) first after, 0) := by
  by_cases h : before = after
  · subst after
    simp [reopen, publish, settle, retry, allowed, fresh, Nat.add_assoc]
  · simp [reopen, publish, settle, retry, allowed, fresh, Nat.add_assoc, h]

def vector : List Nat := [4,6,6,0]
theorem reachable : Learn [] [(1,3)] 1 [(1,3)] ∧ allowed (3,3) = false ∧
    allowed (4,3) = false ∧
    (let stored := publish 3 1 none (some 2)
     [(retry 3 1 none).value, stored.value, (reopen stored).1, (reopen stored).2] = vector) := by
  refine ⟨.add (e := (1,3)) (by decide) (by decide) (.stop _ _), ?_⟩
  decide
end Discovery
