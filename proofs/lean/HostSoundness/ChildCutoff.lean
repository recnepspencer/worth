/- Assumptions & Code-Path Map
System guarantee: settle_eq_cold, settle_asks_subset (ordered prefix),
equal_revoked_never_released, evicted_child_is_recomputed. A recall hit refines settlement
(recall_refines_settle, recall_eq_cold) and needs no child run
(recall_runs_no_child).
Modeled Rust paths: crates/worth-query-host/src/memo/answers/engine.rs
Engine::walk, Engine::advance, Engine::compute, crates/worth-query-host/src/memo/answers/engine/publish.rs
Engine::finish and crates/worth-query-runtime/src/kernel/child_cutoff.rs
child_cutoff. Edge.now is the child's same-pin cold answer. Equal digests
identify equal tagged answers (environment assumption); deterministic recipes
whose direct observations and ordered answers agree give the same result.
The clean hypothesis is the contract of the reverse edges in
crates/worth-relational/src/readings/branch.rs Branch::advance and Branch::remove.
Authority includes the final grant and strict time fence. Mutants skip a
changed digest, continue past a mismatch, retain an eviction or bypass refusal.
For recall, kept is the recursive result of checking a selected child
without running it, including durable lookup. It is independent of residency.
Engine::compute stops the walk on a miss. Engine::validate in
crates/worth-query-host/src/memo/answers/engine/validate.rs checks equality.
Engine::publish fences release even after a miss. The recall entry point in
crates/worth-query-host/src/memo/answers/engine/root.rs discards partial hits.
Mutants omit the child availability, authority or reuse check.
Unmodeled Rust paths: scheduling, codecs, storage and the policy evaluator.
recallOnly assumes termination. Engine::walk guards it with a set of active frame identities.
Rust witnesses: crates/worth-query-open/tests/suite/footprint_memo/asked/conformance.rs::ordered_cutoff_matches_the_proved_vectors
and crates/worth-query-open/tests/suite/footprint_memo/asked/recall.rs::recall_matches_the_proved_child_edits
-/
namespace ChildCutoff

structure Edge where
  old : Nat
  now : Nat
  suspect : Bool
  resident : Bool
  stopped : Bool
  deriving DecidableEq

def needs (e : Edge) : Bool := e.suspect || !e.resident

def Clean (xs : List Edge) : Prop :=
  ∀ e ∈ xs, needs e = false → e.old = e.now

-- The stream of suspect questions visited, and the decision at its end.
inductive Decision where
  | reuse | run | abort
  deriving DecidableEq

def inspect : List Edge → List Edge × Decision
  | [] => ([], .reuse)
  | e :: es =>
    if needs e then
      if e.stopped then ([e], .abort)
      else if e.old != e.now then ([e], .run)
      else let rest := inspect es; (e :: rest.1, rest.2)
    else inspect es

theorem settle_asks_subset (xs : List Edge) :
    (inspect xs).1 <+: xs.filter needs := by
  induction xs with
  | nil => exact ⟨[], rfl⟩
  | cons e es ih =>
    by_cases h : needs e = true
    · obtain ⟨tail, ht⟩ := ih
      simp only [inspect, h, ite_true, List.filter_cons_of_pos]
      split
      · exact ⟨es.filter needs, rfl⟩
      · split
        · exact ⟨es.filter needs, rfl⟩
        · exact ⟨tail, by simp [ht]⟩
    · simpa [inspect, h] using ih

theorem evicted_child_is_recomputed (e : Edge) (xs : List Edge) (h : e.resident = false) :
    (inspect (e :: xs)).1.head? = some e := by
  simp [inspect, needs, h]
  split
  · rfl
  · split <;> rfl

theorem reuse_inputs (xs : List Edge) (clean : Clean xs) (h : (inspect xs).2 = .reuse) :
    xs.map Edge.old = xs.map Edge.now := by
  induction xs with
  | nil => rfl
  | cons e es ih =>
    have tail : Clean es := fun a ha => clean a (List.mem_cons_of_mem _ ha)
    by_cases n : needs e = true
    · simp only [inspect, n, ite_true] at h
      split at h
      · contradiction
      split at h
      · contradiction
      next eq => simp [ih tail h, show e.old = e.now by simpa using eq]
    · have same := clean e (by simp) (by simpa using n)
      simp [inspect, n] at h
      simp [same, ih tail h]

def settle (run : List Nat → Nat) (xs : List Edge) (direct allowed : Bool) : Option Nat :=
  if !allowed then none
  else if !direct then some (run (xs.map Edge.now))
  else match (inspect xs).2 with
    | .abort => none
    | .run => some (run (xs.map Edge.now))
    | .reuse => some (run (xs.map Edge.old))

theorem settle_eq_cold (run : List Nat → Nat) (xs : List Edge) (direct allowed : Bool)
    (value : Nat) (clean : Clean xs) (h : settle run xs direct allowed = some value) :
    allowed = true ∧ value = run (xs.map Edge.now) := by
  cases allowed <;> cases direct <;> simp [settle] at h ⊢
  · exact h.symm
  · split at h
    · contradiction
    · exact (Option.some.inj h).symm
    next he => rw [← reuse_inputs xs clean he]; exact (Option.some.inj h).symm

theorem equal_revoked_never_released (run : List Nat → Nat) (xs : List Edge) (direct : Bool) :
    settle run xs direct false = none := by simp [settle]

-- As in settle, run on old inputs denotes the already stored result.
def recallOnly (run : List Nat → Nat) (xs : List Edge) (direct allowed : Bool)
    (kept : Edge → Bool) : Option Nat :=
  if allowed && direct && (inspect xs).1.all kept && decide ((inspect xs).2 = .reuse)
  then some (run (xs.map Edge.old))
  else none

theorem recall_refines_settle (run : List Nat → Nat) (xs : List Edge) (direct allowed : Bool)
    (kept : Edge → Bool) (value : Nat) (h : recallOnly run xs direct allowed kept = some value) :
    settle run xs direct allowed = some value := by
  unfold recallOnly at h
  split at h
  · next guard =>
      simp only [Bool.and_eq_true, decide_eq_true_eq] at guard
      obtain ⟨⟨⟨ha, hd⟩, _⟩, hr⟩ := guard
      simpa [settle, ha, hd, hr] using h
  · contradiction

theorem recall_eq_cold (run : List Nat → Nat) (xs : List Edge) (direct allowed : Bool)
    (kept : Edge → Bool) (value : Nat) (clean : Clean xs)
    (h : recallOnly run xs direct allowed kept = some value) :
    allowed = true ∧ value = run (xs.map Edge.now) :=
  settle_eq_cold run xs direct allowed value clean
    (recall_refines_settle run xs direct allowed kept value h)

theorem recall_runs_no_child (run : List Nat → Nat) (xs : List Edge) (direct allowed : Bool)
    (kept : Edge → Bool) (value : Nat) (h : recallOnly run xs direct allowed kept = some value) :
    ∀ e ∈ (inspect xs).1, kept e = true := by
  unfold recallOnly at h
  split at h
  · next guard =>
      simp only [Bool.and_eq_true] at guard
      exact List.all_eq_true.mp guard.1.2
  · contradiction

-- Editing weight crosses the leaf even when the band stays the same.
def recalled (x : Nat) : Nat :=
  let edge : Edge := ⟨0, x / 10, x != 0, true, false⟩
  if (recallOnly List.sum [edge] true true (fun _ => x == 0)).isSome then 1 else 0

def recallCases : List Nat := [0, 7, 12]
theorem recall_vector : recallCases.map recalled = [1, 0, 0] := by decide

def band (x : Nat) : Nat × Nat :=
  let edge : Edge := ⟨0, x / 10, true, true, false⟩
  let result := settle List.sum [edge] true true
  (if (inspect [edge]).2 = .run then 3 else 1, result.getD 99)

def edits : List Nat := [7, 12, 99]
theorem band_vector : edits.map band = [(1,0),(3,1),(3,9)] := by decide

def changed : Edge := ⟨0,1,true,true,false⟩
def retired : Edge := ⟨1,1,true,false,true⟩
theorem switch_vector : inspect [changed,retired] = ([changed], .run) := by decide
theorem stopped_vector : inspect [retired] = ([retired], .abort) := by decide
end ChildCutoff
