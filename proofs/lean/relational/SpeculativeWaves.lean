/- Assumptions & Code-Path Map

System guarantee. SpeculativeWaves.settlement_is_serial proves equality of
the entire state at every publication depth, including the final quiescent
state. The pending set is recomputed after *each* publication. In particular
a newly emitted child can precede the next cached rank. The theorem works
for arbitrary initial caches, wake schedules, window sizes and state types.

Modeled Rust paths. Environment assumptions are a
fixed schema, pure producer functions of their complete observations, exact
encoding of those observations as lists of naturals, and deterministic
publication on the current head. State includes graph, rows, wakes, names,
links, policy outcomes and errors. The model factors a callback into its
observations and the answer computed from them. Proposal.computed is
constructed on the worker. Publication must still check that the entry
belongs to the frontier (binding mutant) and that its observations hold.
The Rust refinement obligations are as follows.

* crates/worth-signal/src/graph/stage.rs Graph::admissible restricts a wave
  to its original owner, schema, revision, snapshot, clock and clean skips.
  crates/worth-signal/src/graph/reads/replay.rs Reads::replay_exact checks
  bindings, exact stamps and branch clock on transfer. It rejects held and
  tolerant inputs conservatively. Environment assumption: callbacks do not
  use Reads::revision, which is absent from the recorded reads.
  crates/worth-relational/src/commit/settle/speculate/stage.rs accept_stage
  runs canonical verification even for skipped slots. Mutants graph,
  tolerant, clock, skipped. guards_are_needed gives individual
  counterexamples, including an exact-stamp-only change.
* crates/worth-relational/src/commit/settle/speculate/stage.rs capture_stage,
  translate_stage, rebind_stage and stage_conflicts cover private phase translation, emitted
  subject identity, watch answers and both images of intervening changes.
  watches encodes spatial, interval, predecessor, successor, rank-gap and
  prefix observations including misses. Mutants watches, subjects, plan only.
* crates/worth-relational/src/commit/settle/publish.rs Publication::publish,
  crates/worth-relational/src/commit/settle/reads.rs fence_reads,
  crates/worth-relational/src/commit/settle/materialize.rs materialize,
  crates/worth-relational/src/commit/emissions.rs materialize and
  crates/worth-relational/src/commit/emissions/links.rs links::replace
  always run on the settled prefix. context encodes any naming, link or policy
  inputs visible to the producer. Mutant context. Publication-only checks
  belong to install and run even on a cache hit.
* crates/worth-relational/src/commit/settle/ready/window.rs OrderedReady::speculation_window and
  crates/worth-exec/src/ordered.rs Work::speculate_ordered_waves
  implement order and speculative wave execution. crates/worth-relational/src/commit/tx/open.rs Tx::settlement_overlay and
  crates/worth-relational/src/commit/settle/speculate.rs evaluate_chain isolate workers. Publication::speculate_undeclared
  retains disjoint ranks and retries conflicting suffixes.
  Mutants leak, eager, drop, reverse, suffix. pair_conforms, isolated_probe
  and deferred_waits exercise these paths. private_prefix proves isolation. The Rust suite in
  crates/worth-relational/tests/suite/producer_fences/ranked_waves/chains/formal_vectors.rs reads waveVector from this file.

Unmodeled Rust paths. No proof of dependency capture completeness, callback
purity, storage encoding, hash collision resistance, scheduler liveness,
resource limits, crash recovery or graph hydration. Conservative refusals
are cache misses. Bounds on speculation affect cost only. Quiescence is
conditional on termination of the shared serial computation.

Rust witnesses:
  crates/worth-relational/tests/suite/producer_fences/ranked_waves/chains/formal_vectors.rs::published_boundaries_and_retained_work_match_the_verified_runs
-/
namespace SpeculativeWaves

abbrev Key := Nat × Nat

structure Reads where
  graph : List Nat := []
  tolerant : List Nat := []
  clock : Nat := 0
  skipped : List Nat := []
  watches : List Nat := []
  subjects : List Nat := []
  context : List Nat := []
  deriving DecidableEq

def valid (a b : Reads) : Bool :=
  a.graph == b.graph && a.tolerant == b.tolerant &&
  a.clock == b.clock && a.skipped == b.skipped &&
  a.watches == b.watches && a.subjects == b.subjects &&
  a.context == b.context

theorem complete {a b : Reads} (h : valid a b = true) : a = b := by
  cases a
  cases b
  simp [valid] at h
  grind

def changed : List Reads :=
  [{ graph := [1] }, { tolerant := [1] }, { clock := 1 }, { skipped := [1] },
   { watches := [1] }, { subjects := [1] }, { context := [1] }]

-- A callback can distinguish each one-field difference. Omitting the
-- corresponding guard would install 0 from the cache where serial emits 1.
def distinguish (r : Reads) : Nat :=
  r.graph.sum + r.tolerant.sum + r.clock + r.skipped.sum + r.watches.sum +
    r.subjects.sum + r.context.sum

theorem guards_are_needed :
    distinguish {} = 0 ∧
    changed.all (fun r => !valid {} r && distinguish r == 1) = true := by decide

structure Program (σ ν : Type) where
  pending : σ → List Key
  observe : Key → σ → Reads
  compute : Key → Reads → ν
  install : Key → σ → ν → σ

variable {σ ν : Type}

def prior (a b : Key) : Bool :=
  a.1 < b.1 || (a.1 == b.1 && a.2 < b.2)

def frontier (p : Program σ ν) (s : σ) : Option Key :=
  match p.pending s with
  | [] => none
  | a :: rest => some (rest.foldl (fun x y => if prior x y then x else y) a)

def execute (p : Program σ ν) (s : σ) (k : Key) : σ :=
  p.install k s (p.compute k (p.observe k s))

def serial (p : Program σ ν) : Nat → σ → σ
  | 0, s => s
  | n+1, s => match frontier p s with
    | none => s
    | some k => serial p n (execute p s k)

-- The keys include locally discovered children. Each stage sees only
-- earlier stages of this rank, regardless of inter-worker completion order.
structure Proposal (p : Program σ ν) where
  key : Key
  saved : Reads
  answer : ν
  computed : answer = p.compute key saved

abbrev Cache (p : Program σ ν) := List (Proposal p)

def predecessors (ready : List Key) (k : Key) : List Key :=
  ready.filter (fun j => j.1 == k.1 && prior j k)

theorem private_prefix (ready : List Key) (j k : Key) (h : j ∈ predecessors ready k) :
    j.1 = k.1 ∧ j.2 < k.2 := by
  simp [predecessors, prior] at h
  grind

def speculate (p : Program σ ν) (base : σ) (keys : List Key)
    (deferred : Key → Bool) : Cache p :=
  let ready := keys.filter (fun k => !deferred k)
  ready.map fun k =>
    let overlay := (predecessors ready k).foldl (execute p) base
    let saved := p.observe k overlay
    ⟨k, saved, p.compute k saved, rfl⟩

def reusable (_k : Key) (saved now : Reads) : Bool :=
  valid saved now

def retire {p : Program σ ν} (cache : Cache p) (k : Key) (hit : Bool) : Cache p :=
  cache.filter fun e => prior k e.key && (hit || e.key.1 != k.1)

structure Run (p : Program σ ν) where
  state : σ
  cache : Cache p
  accepted : List Key := []

def publish (p : Program σ ν) (s : σ) (k : Key) (old : Option (Proposal p)) : σ × Bool :=
  match old with
  | some ticket =>
    if ticket.key == k && reusable k ticket.saved (p.observe k s) then
      (p.install k s ticket.answer, true)
    else (execute p s k, false)
  | none => (execute p s k, false)

theorem publish_exact (p : Program σ ν) (s : σ) (k : Key) (old : Option (Proposal p)) :
    (publish p s k old).1 = execute p s k := by
  cases old with
  | none => rfl
  | some ticket =>
    simp only [publish]
    split
    · rename_i h
      simp only [Bool.and_eq_true, beq_iff_eq, reusable] at h
      rw [ticket.computed, h.1, complete h.2]
      rfl
    · rfl

-- A refill can choose any new proposals. A nonempty cache survives
-- rescans. Each hit is validated at its own frontier, including stage 2.
def waves (p : Program σ ν) (refill : σ → Cache p) : Nat → Run p → Run p
  | 0, r => r
  | n+1, r => match frontier p r.state with
    | none => r
    | some k =>
      let c := if r.cache.isEmpty then refill r.state else r.cache
      let step := publish p r.state k (c.find? (fun t => t.key == k))
      waves p refill n ⟨step.1, retire c k step.2,
        if step.2 then k :: r.accepted else r.accepted⟩

theorem settlement_is_serial (p : Program σ ν) (refill : σ → Cache p) (n : Nat) (r : Run p) :
    (waves p refill n r).state = serial p n r.state := by
  induction n generalizing r with
  | zero => rfl
  | succ n ih =>
    rw [waves, serial]
    cases frontier p r.state with
    | none => rfl
    | some k => simp only [ih, publish_exact]

-- Two ranks after stock. Publishing a plan immediately schedules its own
-- kernel, then support and boundary. The kernel alone observes the other box.
structure Pair where
  todo : List Key := [(3,0), (2,0)]
  current : Nat := 0
  left : Nat := 0
  right : Nat := 0

def jobs : List Key := [(2,0), (2,2), (2,5), (2,6), (3,0), (3,2), (3,5), (3,6)]

def child (k : Key) : List Key :=
  if k.2 == 6 then [] else [(k.1, if k.2 == 0 then 2 else if k.2 == 2 then 5 else 6)]

def pair (hit : Bool) : Program Pair Nat where
  pending := Pair.todo
  observe := fun k s =>
    if k.2 == 0 then { graph := [if k.1 == 2 || hit then 20 else 30] }
    else if k.2 == 2 then
      { graph := [s.current], watches := [1 + if k.1 == 3 && hit then s.left else 0] }
    else { graph := [s.current] }
  compute := fun _ r => r.graph.sum + r.watches.sum
  install := fun k s v =>
    { todo := s.todo.erase k ++ child k, current := v,
      left := if k == (2,6) then v else s.left,
      right := if k == (3,6) then v else s.right }

def plans (hit : Bool) := speculate (pair hit) {} jobs (fun _ => false)

-- An earlier publication can leave the plan untouched yet change its
-- kernel from 21 to 42. Using the plan's certificate for both loses a hit.
theorem plan_cannot_certify_a_kernel :
    let p := pair true
    let overlay : Pair := { current := 20 }
    let settled := { overlay with left := 21 }
    p.observe (3,0) overlay = p.observe (3,0) settled ∧
    (execute p overlay (3,2)).current = 21 ∧
    (execute p settled (3,2)).current = 42 := by decide

theorem isolated_probe :
    ((plans true).find? (fun t => t.key == (3,2))).map (fun t => t.saved.watches) = some [1] := by decide

theorem deferred_waits :
    (speculate (pair true) {} jobs (fun k => k.1 == 3)).length = 4 := by decide

theorem suffix_is_cut :
    (retire (plans true) (3,2) false).isEmpty = true := by decide

def outcome (hit : Bool) : Run (pair hit) :=
  waves (pair hit) (fun _ => []) 8 ⟨{}, plans hit, []⟩

def observePair (hit : Bool) : List Nat :=
  let r := outcome hit
  let kept := r.accepted.filter (fun k => k.1 == 3)
  [r.state.left, r.state.right, r.accepted.length, 8 - r.accepted.length,
    kept.length, if kept.contains (3,2) then 1 else 2]

def waveVector : List Nat := [21, 31, 8, 0, 4, 1, 21, 42, 5, 3, 1, 2]

theorem pair_conforms :
    observePair false ++ observePair true = waveVector := by decide

end SpeculativeWaves
