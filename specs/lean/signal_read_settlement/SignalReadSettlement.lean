/-
Settling a Signal runtime read without a planner pass over a settled closure,
and hashing canonical JSON without buffering it.

Mirrors (worth-signal `logic/`)
  transaction/runtime/execution/request_order.rs
      `requested_dependency_order`        -> `closure`, `Closed`
      `classify_requested_closure`        -> `settled`
  transaction/runtime/execution/runtime_execution/access.rs
      `read_serial`                       -> `readNew`
      (master `0fa3c9b44a`: one single-target pass per member, then a
       confirmation pass)                 -> `readOld`
  planner/planning/unsettled_paths.rs
      `required[index] = !Clean || dependency_requires_work` -> `required`
  transaction/runtime/state/canonical_digest.rs
      `canonical_digest` (streamed)       -> `streamed`, `hexNew`
      (master: `to_vec`, then one `format!` per digest byte)
                                          -> `buffered`, `hexOld`

A read settles every member of the target's requested dependency closure as a
direct target and repeats until a pass executes nothing, because evaluation
can discover new dependencies. On master every pass planned each member
separately and a final pass re-planned every member only to confirm nothing
ran: a clean two-node read cost two planner passes, a dirty one four. Now a
pass first classifies the closure. The planner includes a node exactly when it
is not clean or a dependency it cares about is included (`required`); a
closure holds every node above the target, so when every member is clean no
member is required and a planner pass would schedule nothing. The read then
returns at once; otherwise it plans the whole closure in one pass.

Graph states, dependencies and `cares_about_change` are parameters, so the
results hold for every graph. The planner pass over the closure and the
evaluation it runs are abstracted as `pass`; the hypothesis `hpass` is exactly
`settled_closure_schedules_nothing` (a pass over a settled closure schedules
nothing and changes only temporal admission, which the shortcut also runs).
That one combined plan reaches the state per-member plans reach is planner
semantics outside this model; the Rust differential test
`read_matches_member_by_member_settlement_of_the_requested_closure` checks it.

  * `settled_closure_not_required`, `settled_closed_set_not_required`,
    `settled_closure_schedules_nothing`: a settled closure has no required
    member at any discovery depth, so a planner pass schedules no task;
  * `readNew_eq_readOld`: the shortcut returns exactly what the old loop
    returns, for every pass function satisfying `hpass`, with no more planner
    passes; `settled_read_plans_nothing`: a settled read plans zero passes
    where the old loop planned one;
  * `vector_dirty_ancestor_*`: the scenario of
    `read_settles_a_dirty_ancestor_above_a_clean_target` (source changed,
    target still clean); `mutant_target_only_is_caught`: classifying by the
    target's own state alone would return a stale value there;
  * `streamed_eq_buffered`: absorbing the serialized chunks one write at a
    time yields the hash state of absorbing their concatenation;
    `hexNew_eq_hexOld`, `hexNew_allocates_once`: one preallocated string
    renders the same digits the per-byte strings did, with one allocation
    instead of one per byte plus the joined result.
-/

-- proof-mirror: crates/worth-signal/src/logic/transaction/runtime/execution/request_order.rs:7-52 sha256:4b3e2e0cc84aa5b44952482c00cceec228f9fec9f22e6a3c636449c535e55020
-- proof-mirror: crates/worth-signal/src/logic/transaction/runtime/execution/runtime_execution/access.rs:62-91 sha256:7320a63dca1fa5c46a6a4e075ccc5e75f53d114636bb7239f79308ce447a8f40
-- proof-mirror: crates/worth-signal/src/logic/planner/planning/unsettled_paths.rs:66-88 sha256:ab31d794ac07107b1ccb2dedeb3f840d60ae73ad4d49bd24e77668213f377c33
-- proof-mirror: crates/worth-signal/src/logic/transaction/runtime/state/canonical_digest.rs:10-27 sha256:f12b6bf88b8226cc05e6a025008de8f6fbf3f384c223bdaee392b290ad609722
-- proof-mirror: crates/worth-foundational-identities/src/identities/category_ids.rs:80-87 sha256:193a9e6b8fb75f782ecf4079e6ba48d6d065756247488f2a3c458584f648bb9c

namespace SignalReadSettlement

/-! ## Graph snapshot and the planner's unsettled-path predicate -/

structure Graph where
  deps : Nat → List Nat
  clean : Nat → Bool
  /-- `contract.cares_about_change` for the edge from a node to a dependency. -/
  cares : Nat → Nat → Bool

/-- `discover_unsettled_dependency_paths`: required when not clean, or when a
dependency the node cares about is required (`k` bounds the depth examined). -/
def required (g : Graph) : Nat → Nat → Bool
  | 0, n => !g.clean n
  | k + 1, n => !g.clean n || (g.deps n).any (fun d => g.cares n d && required g k d)

/-- `requested_dependency_order` to depth `k`; repeated members are harmless. -/
def closure (g : Graph) : Nat → Nat → List Nat
  | 0, n => [n]
  | k + 1, n => n :: (g.deps n).flatMap (closure g k)

/-- `classify_requested_closure`: `Settled` exactly when every member is clean. -/
def settled (g : Graph) (order : List Nat) : Bool := order.all g.clean

/-- The Rust order is closed: every discovered node pushes all its dependencies. -/
def Closed (g : Graph) (s : List Nat) : Prop := ∀ n ∈ s, ∀ d ∈ g.deps n, d ∈ s

/-- Tasks a `Default`-mode planner pass schedules over `targets`. -/
def scheduled (g : Graph) (k : Nat) (targets : List Nat) : Nat :=
  (targets.filter (required g k)).length

theorem settled_closure_not_required (g : Graph) :
    ∀ k n, settled g (closure g k n) = true → required g k n = false := by
  intro k
  induction k with
  | zero =>
    intro n h
    simp only [settled, closure, List.all_cons, List.all_nil, Bool.and_true] at h
    simp [required, h]
  | succ k ih =>
    intro n h
    simp only [settled, closure, List.all_cons, Bool.and_eq_true, List.all_eq_true,
      List.mem_flatMap] at h
    obtain ⟨hn, hrest⟩ := h
    simp only [required, hn, Bool.not_true, Bool.false_or, List.any_eq_false,
      Bool.and_eq_true, not_and]
    intro d hd _
    have hd' : settled g (closure g k d) = true := by
      simp only [settled, List.all_eq_true]
      intro m hm
      exact hrest m ⟨d, hd, hm⟩
    simp [ih d hd']

theorem settled_closed_set_not_required (g : Graph) (s : List Nat) (hc : Closed g s)
    (hs : settled g s = true) : ∀ k, ∀ n ∈ s, required g k n = false := by
  simp only [settled, List.all_eq_true] at hs
  intro k
  induction k with
  | zero => intro n hn; simp [required, hs n hn]
  | succ k ih =>
    intro n hn
    simp only [required, hs n hn, Bool.not_true, Bool.false_or, List.any_eq_false,
      Bool.and_eq_true, not_and]
    intro d hd _
    simp [ih d (hc n hn d hd)]

theorem settled_closure_schedules_nothing (g : Graph) (s : List Nat) (hc : Closed g s)
    (hs : settled g s = true) (k : Nat) : scheduled g k s = 0 := by
  have hreq := settled_closed_set_not_required g s hc hs k
  simp only [scheduled, List.length_eq_zero_iff, List.filter_eq_nil_iff]
  intro n hn
  simp [hreq n hn]

/-! ## The read loop, counting planner passes -/

structure TimeM (α : Type) where
  value : α
  steps : Nat

section Loop

variable {σ : Type} (isSettled : σ → Bool) (admitWakes : σ → σ) (pass : σ → σ × Nat × Nat)

/-- Master: every pass plans; it converges when a pass schedules or executes nothing. -/
def readOld : Nat → σ → TimeM (Option σ)
  | 0, _ => ⟨none, 0⟩
  | f + 1, s =>
    let (s', sch, ex) := pass s
    if sch = 0 ∨ ex = 0 then ⟨some s', 1⟩
    else let r := readOld f s'; ⟨r.value, r.steps + 1⟩

/-- Now: a settled closure returns after temporal admission without planning. -/
def readNew : Nat → σ → TimeM (Option σ)
  | 0, _ => ⟨none, 0⟩
  | f + 1, s =>
    if isSettled s then ⟨some (admitWakes s), 0⟩
    else
      let (s', sch, ex) := pass s
      if sch = 0 ∨ ex = 0 then ⟨some s', 1⟩
      else let r := readNew f s'; ⟨r.value, r.steps + 1⟩

theorem readNew_eq_readOld (hpass : ∀ s, isSettled s = true → pass s = (admitWakes s, 0, 0)) :
    ∀ f s, (readNew isSettled admitWakes pass f s).value = (readOld pass f s).value ∧
      (readNew isSettled admitWakes pass f s).steps ≤ (readOld pass f s).steps := by
  intro f
  induction f with
  | zero => intro s; simp [readNew, readOld]
  | succ f ih =>
    intro s
    by_cases h : isSettled s = true
    · simp [readNew, readOld, h, hpass s h]
    · have hf : isSettled s = false := by simpa using h
      simp only [readNew, readOld, hf]
      rcases pass s with ⟨s', sch, ex⟩
      by_cases hc : sch = 0 ∨ ex = 0
      · simp [hc]
      · simp only [hc, ite_false]
        exact ⟨(ih s').1, Nat.add_le_add_right (ih s').2 1⟩

theorem settled_read_plans_nothing (hpass : ∀ s, isSettled s = true → pass s = (admitWakes s, 0, 0))
    (f : Nat) (s : σ) (h : isSettled s = true) :
    (readNew isSettled admitWakes pass (f + 1) s).steps = 0 ∧
      (readOld pass (f + 1) s).steps = 1 := by
  simp [readNew, readOld, h, hpass s h]

end Loop

/-! ## Rust conformance: `read_settles_a_dirty_ancestor_above_a_clean_target` -/

/-- source 0 -> near 1 -> far 2 -> target 3; the source changed, nothing else moved. -/
def dirtyAncestor : Graph where
  deps n := if n = 0 then [] else [n - 1]
  clean n := n != 0
  cares _ _ := true

theorem vector_dirty_ancestor_closure : closure dirtyAncestor 3 3 = [3, 2, 1, 0] := by decide

theorem vector_dirty_ancestor_unsettled :
    settled dirtyAncestor (closure dirtyAncestor 3 3) = false := by decide

theorem vector_dirty_ancestor_target_required : required dirtyAncestor 3 3 = true := by decide

/-- Classifying by the target alone (`!matches!(get_state(target), Clean)`). -/
def settledTargetOnly (g : Graph) (target : Nat) : Bool := g.clean target

theorem mutant_target_only_is_caught :
    settledTargetOnly dirtyAncestor 3 = true ∧ required dirtyAncestor 3 3 = true := by decide

/-! ## Canonical digest: streamed hashing and one-string hex rendering -/

/-- A hash absorbs bytes in order: `Sha256::update` folds a chunk into the state. -/
def absorb {S : Type} (step : S → UInt8 → S) (state : S) (chunk : List UInt8) : S :=
  chunk.foldl step state

/-- `serde_json::to_vec` then one `Sha256::digest` over the whole buffer. -/
def buffered {S : Type} (step : S → UInt8 → S) (init : S) (chunks : List (List UInt8)) : S :=
  absorb step init chunks.flatten

/-- `serde_json::to_writer` into the hasher: one `update` per write. -/
def streamed {S : Type} (step : S → UInt8 → S) (init : S) (chunks : List (List UInt8)) : S :=
  chunks.foldl (absorb step) init

theorem streamed_eq_buffered {S : Type} (step : S → UInt8 → S) :
    ∀ (chunks : List (List UInt8)) (init : S), streamed step init chunks = buffered step init chunks := by
  intro chunks
  induction chunks with
  | nil => intro init; simp [streamed, buffered, absorb]
  | cons c cs ih =>
    intro init
    simp only [streamed, List.foldl_cons] at ih ⊢
    rw [ih]
    simp [buffered, absorb, List.flatten_cons, List.foldl_append]

/-- `format!("{byte:02x}")`: two lowercase digits per byte. -/
def hexDigit (v : Nat) : Char := if v < 10 then Char.ofNat (48 + v) else Char.ofNat (87 + v)

def hexByte (b : UInt8) : List Char := [hexDigit (b.toNat / 16), hexDigit (b.toNat % 16)]

/-- Master: one string per byte, then the joined result (`collect::<String>`). -/
def hexOld (bytes : List UInt8) : TimeM (List Char) :=
  ⟨(bytes.map hexByte).foldr (· ++ ·) [], bytes.length + 1⟩

/-- `render_hex`: `write!` each byte into one `String::with_capacity(64)`. -/
def hexNew (bytes : List UInt8) : TimeM (List Char) :=
  ⟨bytes.foldl (fun acc b => acc ++ hexByte b) [], 1⟩

theorem hexNew_eq_hexOld (bytes : List UInt8) : (hexNew bytes).value = (hexOld bytes).value := by
  simp only [hexNew, hexOld]
  suffices h : ∀ (acc : List Char), bytes.foldl (fun acc b => acc ++ hexByte b) acc =
      acc ++ (bytes.map hexByte).foldr (· ++ ·) [] by simpa using h []
  induction bytes with
  | nil => intro acc; simp
  | cons b bs ih => intro acc; simp [ih, List.append_assoc]

theorem hexNew_allocates_once (bytes : List UInt8) (h : bytes.length = 32) :
    (hexNew bytes).steps = 1 ∧ (hexOld bytes).steps = 33 := by
  simp [hexNew, hexOld, h]

end SignalReadSettlement
