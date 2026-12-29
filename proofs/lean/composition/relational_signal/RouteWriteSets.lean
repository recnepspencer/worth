/-
Every commit route tells the derived engine about every input it changed.

`SignalEquiv.settle_equals_scratch` proves that an incremental settlement
equals an evaluation from scratch, given that the commit reports every input
it changed. This model discharges that hypothesis. It has a home with
commits, branches and the settled state each branch keeps for its head, and
every route that moves a branch: a transaction's commit, the three-way
routes (merge, cherry-pick, revert, reapply), a commit rebased onto a head
that moved, fast-forward, undo, redo, fork, deletion, and the loss of the
kept state at a reopen.

* `route_reports_every_change`: the write list each settling route hands the
  engine names every input whose value the route changes.
* `merge_writes_every_difference`: a three-way route writes exactly the merge
  of the whole row spaces, though it only visits keys a side changed.
* `rebased_commit_is_scratch`: a commit settled on one head and landed on
  another is right on the new head when its reads still hold there and its
  writes reach no target it did not settle.
* `outputs_always_scratch`: after any sequence of routes, the outputs stored
  at every branch head, and the state kept for it, are what evaluating every
  target from scratch over the head's inputs gives.

`dropping_a_write_leaves_a_stale_output`,
`state_of_another_head_leaves_a_stale_output`,
`unfenced_rebase_leaves_a_stale_output` and
`moving_without_the_delta_leaves_a_stale_output` show that each rule the
proof uses is needed.
-/

/- Assumptions & Code-Path Map
System guarantee: after any sequence of commit routes, every branch head's
derived outputs equal a from-scratch evaluation over its inputs
(`outputs_always_scratch`); `route_reports_every_change` discharges
assumption A3 of signal_equiv/SignalEquiv.lean.

Assumptions:
  A1 A settling route hands the engine every row write it logs, applied to the
     head it lands on: `settle_derived`
     (crates/worth-relational/src/commit/settle.rs) reads the transaction's
     whole write set, and `stage_commit`
     (crates/worth-relational/src/commit/stage.rs) derives its changes from
     the logged writes over the receiving head's rows.
  A2 A three-way route visits every key either side changed since its base:
     `merge_inputs` (crates/worth-home/src/merge_inputs.rs). That the row
     tree's diff misses no differing key is relational/TreeDiff.lean.
  A3 Kept state is used only at the head it was made for, and is otherwise
     rebuilt: `DerivedHeads::state_at`
     (crates/worth-relational/src/derived/heads.rs).
  A4 A commit rebased onto a moved head lands only if what its settled
     targets read still holds there and its writes reach no other target:
     `derived_holds` (crates/worth-relational/src/commit/fence.rs) and
     `rebase_holds` (crates/worth-relational/src/derived/rewind.rs).
  A5 Undo and redo move the kept state along the first parents by each
     commit's recorded replacements, and drop it where a commit kept none:
     `DbRoot::move_derived` (crates/worth-relational/src/commit/root.rs).
  A6 Environment: derivations are deterministic, and their declared order is
     acyclic; a cycle is refused at settlement.
  Reachability: `routeVector` runs every route in turn, with the outputs
  expected after each; crates/worth-home/tests/suite/route_vectors.rs replays
  it through a home.

Modeled Rust paths:
  crates/worth-relational/src/commit/stage.rs (`stage`),
  crates/worth-relational/src/commit/settle.rs (`settle_derived`),
  crates/worth-relational/src/commit/root.rs (`DbRoot::move_derived`),
  crates/worth-relational/src/commit/fence.rs (`derived_holds`),
  crates/worth-relational/src/derived/heads.rs,
  crates/worth-relational/src/derived/delta.rs (`DerivedDelta::capture`,
  `DerivedDelta::apply`), crates/worth-home/src/merging.rs and
  crates/worth-home/src/replay.rs (the write lists of three-way routes).

Unmodeled Rust paths: range and index reads of a derivation
  (RelationalSignalComposition.lean here), subjects created and deleted
  with their targets, emitted subjects and materialization phases
  (crates/worth-relational/src/commit/settle/materialize.rs), the compact encoding
  and stamp shifting of recorded replacements, replacements first captured by
  an undo (`DerivedDelta::reverse_birth`), several merge bases
  (relational/CrissCross.lean), conflicts, which land nothing, and the rows a
  move publishes to live queries. Courts over a real home:
  courts/dst-court/tests/suite/derived_completeness_dst.rs.

Rust witnesses:
  crates/worth-home/tests/suite/route_vectors.rs::every_commit_route_leaves_the_outputs_the_lean_model_records
  courts/dst-court/tests/suite/derived_completeness_dst.rs::derived_completeness_dst
-/

namespace RouteWriteSets

/-! ## Targets and their evaluation -/

inductive Key where
  | input (index : Nat)
  | node (index : Nat)
  deriving DecidableEq, Repr

/-- A derivation: an answer, or one read and what to do with the value. -/
inductive Comp where
  | ret (value : Nat)
  | read (key : Key) (next : Nat → Comp)

/-- A settled target: its output and the reads that produced it. -/
structure Memo where
  value : Nat
  trace : List (Key × Nat)
  deriving DecidableEq, Repr

abbrev Env := Key → Nat
/-- The authored rows of a snapshot: the cell code at each key. -/
abbrev Inputs := Nat → Nat
abbrev Memos := Nat → Memo

structure Program where
  nodes : Nat → Comp
  total : Nat

def run : Comp → Env → Memo
  | .ret value, _ => ⟨value, []⟩
  | .read key next, env =>
    let rest := run (next (env key)) env
    ⟨rest.value, (key, env key) :: rest.trace⟩

def holds (env : Env) (trace : List (Key × Nat)) : Bool :=
  trace.all fun read => env read.1 == read.2

def blank : Memo := ⟨0, []⟩

/-- What target `index` reads: the inputs, and the targets before it. -/
def envAt (inputs : Inputs) (memos : Memos) (index : Nat) : Env
  | .input n => inputs n
  | .node j => if j < index then (memos j).value else 0

/-- One pass over the first `count` targets in order. -/
def pass (step : Memos → Nat → Memo) : Nat → Memos
  | 0 => fun _ => blank
  | count + 1 => fun j =>
    if j = count then step (pass step count) count else pass step count j

/-- Every target evaluated over `inputs`, keeping nothing. -/
def scratch (p : Program) (inputs : Inputs) : Memos :=
  pass (fun memos j => run (p.nodes j) (envAt inputs memos j)) p.total

/-- Whether a read of `key` by target `j` sees a written input or an output
that moved. -/
def moved (written : List Nat) (old new : Memos) (j : Nat) : Key → Bool
  | .input n => written.contains n
  | .node i => decide (i < j) && (new i).value != (old i).value

def touched (written : List Nat) (old new : Memos) (j : Nat) : Bool :=
  (old j).trace.any fun read => moved written old new j read.1

/-- A target's next state in a settlement over `inputs`: revisited only when
touched, and evaluated only when a recorded read no longer holds. -/
def revisit (p : Program) (old : Memos) (inputs : Inputs) (written : List Nat)
    (memos : Memos) (j : Nat) : Memo :=
  if touched written old memos j then
    if holds (envAt inputs memos j) (old j).trace then old j
    else run (p.nodes j) (envAt inputs memos j)
  else old j

/-- Incremental settlement of `old` over `inputs`. -/
def settle (p : Program) (old : Memos) (inputs : Inputs) (written : List Nat) : Memos :=
  pass (revisit p old inputs written) p.total

/-- `memos` is a fixed point: every target is what it evaluates to. -/
def Evaluated (p : Program) (inputs : Inputs) (memos : Memos) : Prop :=
  (∀ j, j < p.total → memos j = run (p.nodes j) (envAt inputs memos j)) ∧
    ∀ j, p.total ≤ j → memos j = blank

theorem envAt_below {inputs : Inputs} {a b : Memos} {j : Nat} (same : ∀ i, i < j → a i = b i) :
    envAt inputs a j = envAt inputs b j := by
  funext key
  cases key with
  | input n => rfl
  | node i =>
    simp only [envAt]
    split
    · next h => rw [same i h]
    · rfl

theorem evaluated_unique {p : Program} {inputs : Inputs} {a b : Memos}
    (ha : Evaluated p inputs a) (hb : Evaluated p inputs b) : a = b := by
  funext j
  by_cases inside : j < p.total
  · induction j using Nat.strongRecOn with
    | ind j ih =>
      rw [ha.1 j inside, hb.1 j inside, envAt_below fun i hi => ih i hi (by omega)]
  · rw [ha.2 j (by omega), hb.2 j (by omega)]

theorem pass_beyond (step : Memos → Nat → Memo) : ∀ count j, count ≤ j → pass step count j = blank
  | 0, _, _ => rfl
  | count + 1, j, h => by
    simp only [pass]
    rw [ite_eq_right (by omega)]
    exact pass_beyond step count j (by omega)

/-- A pass whose steps look only at earlier targets leaves each target as
its step over the finished pass. -/
theorem pass_at {step : Memos → Nat → Memo}
    (earlier : ∀ a b j, (∀ i, i < j → a i = b i) → step a j = step b j) :
    ∀ count j, j < count → pass step count j = step (pass step count) j := by
  intro count
  induction count with
  | zero => intro j h; omega
  | succ count ih =>
    intro j h
    have kept : ∀ i, i < count → pass step (count + 1) i = pass step count i := by
      intro i hi
      simp only [pass]
      rw [ite_eq_right (by omega)]
    by_cases last : j = count
    · subst last
      rw [earlier (pass step (j + 1)) (pass step j) j kept]
      simp [pass]
    · rw [kept j (by omega), ih j (by omega)]
      exact earlier _ _ _ fun i hi => (kept i (by omega)).symm

theorem scratch_evaluated (p : Program) (inputs : Inputs) :
    Evaluated p inputs (scratch p inputs) :=
  ⟨pass_at (fun _ _ _ same => by rw [envAt_below same]) p.total, pass_beyond _ p.total⟩

theorem run_reads (c : Comp) (env : Env) : ∀ read ∈ (run c env).trace, env read.1 = read.2 := by
  induction c with
  | ret value => simp [run]
  | read key next ih =>
    intro read h
    simp only [run, List.mem_cons] at h
    rcases h with h | h
    · subst h; rfl
    · exact ih _ read h

theorem run_stable (c : Comp) {old new : Env} (h : holds new (run c old).trace = true) :
    run c new = run c old := by
  induction c with
  | ret value => rfl
  | read key next ih =>
    simp only [run, holds, List.all_cons, Bool.and_eq_true, beq_iff_eq] at h ⊢
    rw [h.1, ih (old key) h.2]

/-- A target no write or moved output reaches reads what it read before. -/
theorem untouched_holds {p : Program} {before after : Inputs} {written : List Nat}
    {old new : Memos} {j : Nat}
    (reported : ∀ n, after n ≠ before n → n ∈ written)
    (was : old j = run (p.nodes j) (envAt before old j))
    (untouched : touched written old new j = false) :
    holds (envAt after new j) (old j).trace = true := by
  simp only [holds, List.all_eq_true, beq_iff_eq]
  intro read hread
  have still : moved written old new j read.1 = false := by
    simp only [touched, List.any_eq_false] at untouched
    simpa using untouched read hread
  have saw : envAt before old j read.1 = read.2 := by
    rw [was] at hread
    exact run_reads _ _ read hread
  rw [← saw]
  cases key : read.1 with
  | input n =>
    rw [key] at still
    simp only [moved, List.contains_eq_mem, decide_eq_false_iff_not] at still
    exact Classical.byContradiction fun differs => still (reported n differs)
  | node i =>
    rw [key] at still
    simp only [moved] at still
    simp only [envAt]
    split
    · next below => simpa [below] using still
    · rfl

theorem revisit_below {p : Program} {old : Memos} {inputs : Inputs} {written : List Nat}
    (a b : Memos) (j : Nat) (same : ∀ i, i < j → a i = b i) :
    revisit p old inputs written a j = revisit p old inputs written b j := by
  have reach : touched written old a j = touched written old b j := by
    unfold touched
    congr 1
    funext read
    cases read.1 with
    | input n => rfl
    | node i =>
      by_cases below : i < j
      · simp only [moved, same i below]
      · simp [moved, below]
  simp only [revisit, reach, envAt_below same]

/-- **Settlement.** From a from-scratch state, settling a write list that
names every changed input gives the from-scratch state of the new inputs:
`SignalEquiv.settle_equals_scratch`, restated over this model's home. -/
theorem settle_is_scratch {p : Program} {before after : Inputs} {written : List Nat}
    (reported : ∀ n, after n ≠ before n → n ∈ written) :
    settle p (scratch p before) after written = scratch p after := by
  apply evaluated_unique _ (scratch_evaluated p after)
  have was := (scratch_evaluated p before).1
  refine ⟨fun j inside => ?_, pass_beyond _ p.total⟩
  have here := pass_at (revisit_below (p := p) (old := scratch p before) (inputs := after)
    (written := written)) p.total j inside
  change settle p (scratch p before) after written j =
    revisit p (scratch p before) after written (settle p (scratch p before) after written) j at here
  generalize settle p (scratch p before) after written = memos at here ⊢
  rw [here]
  have stable : holds (envAt after memos j) (scratch p before j).trace = true →
      scratch p before j = run (p.nodes j) (envAt after memos j) := by
    intro h
    rw [was j inside] at h ⊢
    exact (run_stable _ h).symm
  unfold revisit
  split
  · split
    · next h => exact stable h
    · rfl
  · next reach => exact stable (untouched_holds reported (was j inside) (by simpa using reach))

/-! ## Write lists -/

abbrev Writes := List (Nat × Nat)

/-- The inputs after a write list, later writes of a key winning. -/
def apply (inputs : Inputs) : Writes → Inputs
  | [] => inputs
  | (k, v) :: rest => apply (fun n => if n = k then v else inputs n) rest

/-- What a route reports to the engine: every key it logs a write of. -/
def report (writes : Writes) : List Nat := writes.map (·.1)

theorem apply_reports : ∀ (writes : Writes) (inputs : Inputs) (n : Nat),
    apply inputs writes n ≠ inputs n → n ∈ report writes
  | [], _, _, h => absurd rfl h
  | (k, v) :: rest, inputs, n, h => by
    simp only [report, List.map_cons, List.mem_cons]
    by_cases same : n = k
    · exact .inl same
    · refine .inr (apply_reports rest (fun n => if n = k then v else inputs n) n ?_)
      simpa only [apply, ite_eq_right same] using h

/-- One key of a three-way route. `choose` is the side a caller's resolution
takes where both sides changed it differently; without one, nothing lands. -/
def pick (choose : Nat → Bool) (base target source : Inputs) (k : Nat) : Nat :=
  if source k = base k then target k
  else if target k = base k then source k
  else if choose k then source k
  else target k

/-- The writes of a three-way route: of the keys in `keys` either side
changed, those whose merged value differs from the target's. -/
def threeWay (keys : List Nat) (choose : Nat → Bool) (base target source : Inputs) : Writes :=
  (keys.filter fun k => target k != base k || source k != base k).filterMap fun k =>
    if pick choose base target source k = target k then none
    else some (k, pick choose base target source k)

theorem apply_unnamed (writes : Writes) (inputs : Inputs) (n : Nat) (h : n ∉ report writes) :
    apply inputs writes n = inputs n :=
  Classical.byContradiction fun differs => h (apply_reports writes inputs n differs)

theorem apply_agreed {value : Nat → Nat} : ∀ (writes : Writes) (inputs : Inputs) (n : Nat),
    (∀ w ∈ writes, w.2 = value w.1) → n ∈ report writes → apply inputs writes n = value n
  | [], _, _, _, h => by simp [report] at h
  | (k, v) :: rest, inputs, n, agreed, h => by
    simp only [apply]
    by_cases later : n ∈ report rest
    · exact apply_agreed rest _ n (fun w hw => agreed w (List.mem_cons_of_mem _ hw)) later
    · rw [apply_unnamed rest _ n later]
      have here : n = k := by
        simp only [report, List.map_cons, List.mem_cons] at h
        exact h.resolve_right later
      subst here
      simpa using agreed (n, v) List.mem_cons_self

/-- **Three-way routes.** Visiting only the keys a side changed still lands
the merge of the whole row spaces. -/
theorem merge_writes_every_difference {keys : List Nat} {choose : Nat → Bool}
    {base target source : Inputs}
    (visited : ∀ k, target k ≠ base k ∨ source k ≠ base k → k ∈ keys) :
    apply target (threeWay keys choose base target source) = pick choose base target source := by
  funext n
  have agreed : ∀ w ∈ threeWay keys choose base target source,
      w.2 = pick choose base target source w.1 := by
    intro w hw
    simp only [threeWay, List.mem_filterMap] at hw
    obtain ⟨k, _, hk⟩ := hw
    split at hk
    · cases hk
    · cases hk; rfl
  by_cases named : n ∈ report (threeWay keys choose base target source)
  · exact apply_agreed _ _ n agreed named
  · rw [apply_unnamed _ _ n named]
    apply Classical.byContradiction
    intro differs
    apply named
    have changed : source n ≠ base n := by
      intro same
      exact differs (by simp [pick, same])
    simp only [report, threeWay, List.mem_map, List.mem_filterMap, List.mem_filter]
    refine ⟨(n, pick choose base target source n), ⟨n, ⟨visited n (.inr changed), ?_⟩, ?_⟩, rfl⟩
    · simp [changed]
    · rw [ite_eq_right fun same => differs same.symm]

/-! ## The home -/

/-- Each target a commit replaced, with its state before and after. -/
abbrev Delta := Nat → Option (Memo × Memo)

def capture (before after : Memos) : Delta := fun j =>
  if before j = after j then none else some (before j, after j)

def forward (d : Delta) (memos : Memos) : Memos := fun j =>
  match d j with
  | some (_, after) => after
  | none => memos j

def backward (d : Delta) (memos : Memos) : Memos := fun j =>
  match d j with
  | some (before, _) => before
  | none => memos j

/-- A commit: its first parent, the rows of its snapshot (authored inputs and
stored outputs), and its recorded replacements when it kept them. -/
structure Commit where
  parent : Nat
  inputs : Inputs
  outputs : Nat → Nat
  delta : Option Delta

/-- Kept derived state and the head it was made for. -/
structure Entry where
  head : Nat
  memos : Memos

structure Branch where
  head : Nat
  entry : Option Entry

structure Home where
  commits : Nat → Commit
  next : Nat
  branches : Nat → Option Branch

def upd {α : Type} (f : Nat → α) (i : Nat) (v : α) : Nat → α := fun j => if j = i then v else f j

def values (memos : Memos) : Nat → Nat := fun j => (memos j).value

def genesis (p : Program) : Home :=
  ⟨fun _ => ⟨0, fun _ => 0, values (scratch p fun _ => 0), none⟩, 1,
    fun b => if b = 0 then some ⟨0, none⟩ else none⟩

/-- The kept state at commit `head`, only if it was made for it. -/
def entryAt (entry : Option Entry) (head : Nat) : Option Memos :=
  entry.bind fun e => if e.head = head then some e.memos else none

/-- Settles the head's kept state, or rebuilds it when there is none. -/
def settleFrom (p : Program) (kept : Option Memos) (after : Inputs) (writes : Writes) : Memos :=
  match kept with
  | some memos => settle p memos after (report writes)
  | none => scratch p after

inductive Op where
  /-- A transaction's writes on a branch; `keeps` is whether the commit
  records its replacements. -/
  | commit (branch : Nat) (writes : Writes) (keeps : Bool)
  /-- Merge, pick, revert or reapply: the difference from commit `base` to
  commit `source`, brought to the branch's head. -/
  | replay (branch base source : Nat) (choose : Nat → Bool) (keeps : Bool)
  /-- Writes settled over commit `base`, landing on whatever head the branch
  now has. -/
  | rebase (branch base : Nat) (writes : Writes) (keeps : Bool)
  | fastForward (branch source to : Nat)
  | undo (branch : Nat)
  | redo (branch to : Nat)
  | fork (branch source : Nat)
  | delete (branch : Nat)
  /-- A reopen that kept no state for the branch. -/
  | forget (branch : Nat)

/-- Lands `writes` on `branch`, whose head is `head`, with `memos` as the
settled state. -/
def land (h : Home) (branch head : Nat) (writes : Writes) (memos : Memos)
    (delta : Option Delta) : Home :=
  ⟨upd h.commits h.next ⟨head, apply (h.commits head).inputs writes, values memos, delta⟩,
    h.next + 1, upd h.branches branch (some ⟨h.next, some ⟨h.next, memos⟩⟩)⟩

/-- Settles and lands `writes` on the branch's current head. -/
def advance (p : Program) (h : Home) (branch : Nat) (br : Branch) (writes : Writes)
    (keeps : Bool) : Home :=
  let before := (h.commits br.head).inputs
  let kept := entryAt br.entry br.head
  let memos := settleFrom p kept (apply before writes) writes
  land h branch br.head writes memos
    (if keeps then some (capture (kept.getD (scratch p before)) memos) else none)

/-- The state a rebased commit leaves: the targets it settled over its own
base, the rest as the receiving head had them. -/
def landed (p : Program) (head opened : Memos) (after : Inputs) (writes : Writes) : Memos :=
  fun j =>
    if touched (report writes) opened (settle p opened after (report writes)) j then
      settle p opened after (report writes) j
    else head j

/-- The fence of a rebased commit: what its settled targets read holds on the
receiving head, and its writes reach no other target there. -/
def fenced (p : Program) (base head : Inputs) (writes : Writes) (kept : Memos) : Bool :=
  let opened := scratch p base
  let own := settle p opened (apply base writes) (report writes)
  let result := landed p kept opened (apply base writes) writes
  (List.range p.total).all fun j =>
    if touched (report writes) opened own j then
      holds (envAt (apply head writes) result j) (own j).trace
    else !touched (report writes) kept result j

/-- The branch moved to `head`, its kept state moved by `change`, or dropped
where either is missing. -/
def moveBy (br : Branch) (head : Nat) (delta : Option Delta) (change : Delta → Memos → Memos) :
    Branch :=
  ⟨head, match entryAt br.entry br.head, delta with
    | some memos, some d => some ⟨head, change d memos⟩
    | _, _ => none⟩

def Home.point (h : Home) (branch : Nat) (to : Option Branch) : Home :=
  { h with branches := upd h.branches branch to }

def step (p : Program) (keys : List Nat) (h : Home) (op : Op) : Home :=
  match op with
  | .commit b writes keeps =>
    match h.branches b with
    | some br => advance p h b br writes keeps
    | none => h
  | .replay b base source choose keeps =>
    match h.branches b with
    | some br =>
      advance p h b br (threeWay keys choose (h.commits base).inputs (h.commits br.head).inputs
        (h.commits source).inputs) keeps
    | none => h
  | .rebase b base writes keeps =>
    match h.branches b with
    | some br =>
      match entryAt br.entry br.head with
      | some kept =>
        let opened := (h.commits base).inputs
        if fenced p opened (h.commits br.head).inputs writes kept then
          let memos := landed p kept (scratch p opened) (apply opened writes) writes
          land h b br.head writes memos (if keeps then some (capture kept memos) else none)
        else h
      | none => h
    | none => h
  | .fastForward b source to =>
    match h.branches b, h.branches source with
    | some _, some from_ =>
      if to < h.next then
        h.point b (some ⟨to, (entryAt from_.entry to).map fun memos => ⟨to, memos⟩⟩)
      else h
    | _, _ => h
  | .undo b =>
    match h.branches b with
    | some br =>
      let node := h.commits br.head
      h.point b (some (moveBy br node.parent node.delta backward))
    | none => h
  | .redo b to =>
    match h.branches b with
    | some br =>
      let node := h.commits to
      if to < h.next ∧ node.parent = br.head then
        h.point b (some (moveBy br to node.delta forward))
      else h
    | none => h
  | .fork b source =>
    match h.branches source with
    | some br => h.point b (some br)
    | none => h
  | .delete b => h.point b none
  | .forget b =>
    match h.branches b with
    | some br => h.point b (some { br with entry := none })
    | none => h

def play (p : Program) (keys : List Nat) (ops : List Op) : Home :=
  ops.foldl (step p keys) (genesis p)

/-! ## Every route reports, and every head is scratch -/

/-- **Discharge of SignalEquiv A3.** Where a route lands a commit, the inputs
it changes are all among the keys it reports, whatever the route. -/
theorem route_reports_every_change {h : Home} {b head : Nat} {writes : Writes}
    {memos : Memos} {delta : Option Delta} (n : Nat)
    (changed : ((land h b head writes memos delta).commits h.next).inputs n ≠
      (h.commits head).inputs n) : n ∈ report writes := by
  apply apply_reports writes (h.commits head).inputs n
  simpa [land, upd] using changed

structure Inv (p : Program) (h : Home) : Prop where
  outputs : ∀ c, c < h.next → (h.commits c).outputs = values (scratch p (h.commits c).inputs)
  parents : ∀ c, c < h.next → (h.commits c).parent < h.next
  deltas : ∀ c d, c < h.next → (h.commits c).delta = some d →
    d = capture (scratch p (h.commits (h.commits c).parent).inputs) (scratch p (h.commits c).inputs)
  heads : ∀ b br, h.branches b = some br → br.head < h.next
  entries : ∀ b br e, h.branches b = some br → br.entry = some e →
    e.memos = scratch p (h.commits e.head).inputs ∧ e.head < h.next

theorem entryAt_scratch {p : Program} {h : Home} {b head : Nat} {br : Branch} {memos : Memos}
    (inv : Inv p h) (found : h.branches b = some br) (kept : entryAt br.entry head = some memos) :
    memos = scratch p (h.commits head).inputs := by
  unfold entryAt at kept
  cases entry : br.entry with
  | none => simp [entry] at kept
  | some e =>
    rw [entry] at kept
    simp only [Option.bind_some] at kept
    split at kept
    · next same =>
      cases kept
      rw [(inv.entries b br e found entry).1, same]
    · cases kept

theorem forward_capture (a b : Memos) : forward (capture a b) a = b := by
  funext j
  by_cases same : a j = b j <;> simp [forward, capture, same]

theorem backward_capture (a b : Memos) : backward (capture a b) b = a := by
  funext j
  by_cases same : a j = b j <;> simp [backward, capture, same]

theorem land_inv {p : Program} {h : Home} {b head : Nat} {writes : Writes}
    {memos : Memos} {delta : Option Delta} (inv : Inv p h) (known : head < h.next)
    (right : memos = scratch p (apply (h.commits head).inputs writes))
    (recorded : ∀ d, delta = some d → d = capture (scratch p (h.commits head).inputs) memos) :
    Inv p (land h b head writes memos delta) := by
  have old : ∀ c, c < h.next → (land h b head writes memos delta).commits c = h.commits c := by
    intro c hc
    simp only [land, upd]
    rw [ite_eq_right (by omega)]
  have new : (land h b head writes memos delta).commits h.next =
      ⟨head, apply (h.commits head).inputs writes, values memos, delta⟩ := by
    simp [land, upd]
  have grown : (land h b head writes memos delta).next = h.next + 1 := rfl
  refine ⟨fun c hc => ?_, fun c hc => ?_, fun c d hc hd => ?_, fun b' br' hb => ?_,
    fun b' br' e hb he => ?_⟩ <;> rw [grown] at *
  · by_cases last : c = h.next
    · subst last; rw [new]; simp [right]
    · rw [old c (by omega)]; exact inv.outputs c (by omega)
  · by_cases last : c = h.next
    · subst last; rw [new]; dsimp only; omega
    · rw [old c (by omega)]
      have := inv.parents c (by omega)
      omega
  · by_cases last : c = h.next
    · subst last
      rw [new] at hd ⊢
      dsimp only at hd ⊢
      rw [old _ known, recorded d hd, right]
    · rw [old c (by omega)] at hd ⊢
      rw [old _ (inv.parents c (by omega))]
      exact inv.deltas c d (by omega) hd
  · simp only [land, upd] at hb
    split at hb
    · cases hb; dsimp only; omega
    · have := inv.heads b' br' hb
      omega
  · simp only [land, upd] at hb
    split at hb
    · cases hb
      cases he
      dsimp only
      rw [new]
      exact ⟨right, by omega⟩
    · have := inv.entries b' br' e hb he
      rw [old _ this.2]
      exact ⟨this.1, by omega⟩

theorem move_inv {p : Program} {h : Home} {b : Nat} {to : Option Branch} (inv : Inv p h)
    (head : ∀ br, to = some br → br.head < h.next)
    (entry : ∀ br e, to = some br → br.entry = some e →
      e.memos = scratch p (h.commits e.head).inputs ∧ e.head < h.next) :
    Inv p (h.point b to) := by
  refine ⟨inv.outputs, inv.parents, inv.deltas, fun b' br hb => ?_, fun b' br e hb he => ?_⟩ <;>
    simp only [Home.point, upd] at hb <;> split at hb
  · exact head br hb
  · exact inv.heads b' br hb
  · exact entry br e hb he
  · exact inv.entries b' br e hb he

theorem moveBy_inv {p : Program} {h : Home} {b head : Nat} {br : Branch} {delta : Option Delta}
    {change : Delta → Memos → Memos} (inv : Inv p h) (found : h.branches b = some br)
    (known : head < h.next)
    (right : ∀ d, delta = some d →
      change d (scratch p (h.commits br.head).inputs) = scratch p (h.commits head).inputs) :
    Inv p (h.point b (some (moveBy br head delta change))) := by
  refine move_inv inv (fun br' hb => by cases hb; exact known) (fun br' e hb he => ?_)
  cases hb
  simp only [moveBy] at he
  split at he
  · next memos d kept =>
    cases he
    refine ⟨?_, known⟩
    rw [entryAt_scratch inv found kept]
    exact right d rfl
  · cases he

theorem advance_inv {p : Program} {h : Home} {b : Nat} {br : Branch} {writes : Writes}
    {keeps : Bool} (inv : Inv p h) (found : h.branches b = some br) :
    Inv p (advance p h b br writes keeps) := by
  have start : (entryAt br.entry br.head).getD (scratch p (h.commits br.head).inputs) =
      scratch p (h.commits br.head).inputs := by
    cases kept : entryAt br.entry br.head with
    | none => rfl
    | some memos => exact entryAt_scratch inv found kept
  refine land_inv inv (inv.heads b br found) ?_ ?_
  · unfold settleFrom
    split
    · next memos kept =>
      rw [entryAt_scratch inv found kept]
      exact settle_is_scratch fun n => apply_reports writes _ n
    · rfl
  · intro d hd
    rw [start] at hd
    split at hd
    · cases hd; rfl
    · cases hd

/-- **Rebased commits.** Passing the fence is enough: the targets the commit
settled over its own base, with the rest as the receiving head had them, are
the from-scratch state of the receiving head with the writes applied. -/
theorem rebased_commit_is_scratch {p : Program} {base head : Inputs} {writes : Writes}
    (passes : fenced p base head writes (scratch p head) = true) :
    landed p (scratch p head) (scratch p base) (apply base writes) writes =
      scratch p (apply head writes) := by
  apply evaluated_unique _ (scratch_evaluated p _)
  have own := settle_is_scratch (p := p) (before := base) (after := apply base writes)
    (written := report writes) (apply_reports writes base)
  have ownAt := scratch_evaluated p (apply base writes)
  have headAt := scratch_evaluated p head
  simp only [fenced, List.all_eq_true, List.mem_range] at passes
  refine ⟨fun j inside => ?_, fun j outside => ?_⟩
  · have check := passes j inside
    by_cases settled : touched (report writes) (scratch p base)
        (settle p (scratch p base) (apply base writes) (report writes)) j = true
    · rw [ite_eq_left settled] at check
      have here : landed p (scratch p head) (scratch p base) (apply base writes) writes j =
          scratch p (apply base writes) j := by
        simp only [landed]
        rw [ite_eq_left settled, own]
      rw [here, ownAt.1 j inside]
      rw [own, ownAt.1 j inside] at check
      exact (run_stable _ check).symm
    · rw [ite_eq_right settled] at check
      have here : landed p (scratch p head) (scratch p base) (apply base writes) writes j =
          scratch p head j := by
        simp only [landed]
        rw [ite_eq_right settled]
      have still := untouched_holds (p := p) (apply_reports writes head) (headAt.1 j inside)
        (by simpa using check)
      rw [here, headAt.1 j inside]
      rw [headAt.1 j inside] at still
      exact (run_stable _ still).symm
  · have quiet : touched (report writes) (scratch p base)
        (settle p (scratch p base) (apply base writes) (report writes)) j = false := by
      simp [touched, (scratch_evaluated p base).2 j outside, blank]
    simp only [landed]
    rw [ite_eq_right (by simp [quiet])]
    exact headAt.2 j outside

theorem step_inv {p : Program} {keys : List Nat} {h : Home} (inv : Inv p h) (op : Op) :
    Inv p (step p keys h op) := by
  cases op with
  | commit b writes keeps =>
    simp only [step]
    split
    · next br found => exact advance_inv inv found
    · exact inv
  | replay b base source choose keeps =>
    simp only [step]
    split
    · next br found => exact advance_inv inv found
    · exact inv
  | rebase b base writes keeps =>
    simp only [step]
    split
    · next br found =>
      split
      · next kept keeping =>
        split
        · next passes =>
          have right := entryAt_scratch inv found keeping
          subst right
          refine land_inv inv (inv.heads b br found) (rebased_commit_is_scratch passes) ?_
          intro d hd
          split at hd
          · cases hd; rfl
          · cases hd
        · exact inv
      · exact inv
    · exact inv
  | fastForward b source to =>
    simp only [step]
    split
    · next br from_ _ found =>
      split
      · next known =>
        refine move_inv inv (fun br h => by cases h; exact known) (fun br e hb he => ?_)
        cases hb
        simp only [Option.map_eq_some_iff] at he
        obtain ⟨memos, kept, rfl⟩ := he
        exact ⟨entryAt_scratch inv found kept, known⟩
      · exact inv
    · exact inv
  | undo b =>
    simp only [step]
    split
    · next br found =>
      have head := inv.heads b br found
      refine moveBy_inv inv found (inv.parents _ head) fun d recorded => ?_
      rw [inv.deltas _ d head recorded]
      exact backward_capture _ _
    · exact inv
  | redo b to =>
    simp only [step]
    split
    · next br found =>
      split
      · next known =>
        refine moveBy_inv inv found known.1 fun d recorded => ?_
        rw [inv.deltas _ d known.1 recorded, known.2]
        exact forward_capture _ _
      · exact inv
    · exact inv
  | fork b source =>
    simp only [step]
    split
    · next br found =>
      exact move_inv inv (fun br' h => by cases h; exact inv.heads source _ found)
        (fun br' e hb he => by cases hb; exact inv.entries source _ e found he)
    · exact inv
  | delete b => exact move_inv inv (fun _ h => by cases h) (fun _ _ h _ => by cases h)
  | forget b =>
    simp only [step]
    split
    · next br found =>
      exact move_inv inv (fun br' h => by cases h; exact inv.heads b br found)
        (fun br' e hb he => by cases hb; cases he)
    · exact inv

theorem genesis_inv (p : Program) : Inv p (genesis p) := by
  refine ⟨fun _ _ => rfl, fun _ _ => Nat.zero_lt_one, fun _ _ _ h => (by cases h),
    fun b br hb => ?_, fun b br e hb he => ?_⟩ <;> simp only [genesis] at hb <;> split at hb
  · cases hb; exact Nat.zero_lt_one
  · cases hb
  · cases hb; cases he
  · cases hb

theorem play_inv (p : Program) (keys : List Nat) (ops : List Op) : Inv p (play p keys ops) := by
  suffices ∀ (ops : List Op) h, Inv p h → Inv p (ops.foldl (step p keys) h) from this ops _ (genesis_inv p)
  intro ops
  induction ops with
  | nil => exact fun _ inv => inv
  | cons op rest ih => exact fun h inv => ih _ (step_inv inv op)

/-- **Every head is scratch.** After any routes, in any order, each branch
head's stored outputs and any state kept for it are the from-scratch
evaluation of its inputs. -/
theorem outputs_always_scratch (p : Program) (keys : List Nat) (ops : List Op) (b : Nat)
    (br : Branch) (found : (play p keys ops).branches b = some br) :
    ((play p keys ops).commits br.head).outputs =
        values (scratch p ((play p keys ops).commits br.head).inputs) ∧
      ∀ memos, entryAt br.entry br.head = some memos →
        memos = scratch p ((play p keys ops).commits br.head).inputs := by
  have inv := play_inv p keys ops
  exact ⟨inv.outputs _ (inv.heads b br found), fun _ kept => entryAt_scratch inv found kept⟩

/-! ## The rules are needed, and the vector a home replays -/

/-- `chosen = if flag = 1 then x else y` over inputs `flag`, `x` and `y`, then
`scaled = chosen * 10`. -/
def scenario : Program where
  nodes
    | 0 => .read (.input 0) fun flag =>
        if flag = 1 then .read (.input 1) .ret else .read (.input 2) .ret
    | _ => .read (.node 0) fun chosen => .ret (chosen * 10)
  total := 2

def inputsOf (flag x y : Nat) : Inputs
  | 0 => flag
  | 1 => x
  | 2 => y
  | _ => 0

def outputsOf (memos : Memos) : List Nat := [(memos 0).value, (memos 1).value]

/-- A route that reports all but one of the writes it logs leaves that
write's readers as they were. -/
theorem dropping_a_write_leaves_a_stale_output :
    let before := inputsOf 1 7 5
    let writes := [(1, 9), (2, 6)]
    outputsOf (settle scenario (scratch scenario before) (apply before writes)
        (report (writes.drop 1))) = [7, 70] ∧
      outputsOf (scratch scenario (apply before writes)) = [9, 90] := by
  decide

/-- State kept for another head, settled with exactly the writes since this
one, keeps that head's outputs. -/
theorem state_of_another_head_leaves_a_stale_output :
    let other := inputsOf 1 7 5
    let head := inputsOf 0 7 5
    let writes := [(2, 6)]
    outputsOf (settle scenario (scratch scenario other) (apply head writes) (report writes)) =
        [7, 70] ∧
      outputsOf (scratch scenario (apply head writes)) = [6, 60] := by
  decide

/-- A commit writes `y` while nothing reads it and settles nothing; the head
it lands on reads `y`. The fence refuses it, and landing it anyway leaves the
old output. -/
theorem unfenced_rebase_leaves_a_stale_output :
    let base := inputsOf 1 7 5
    let head := inputsOf 0 7 5
    let writes := [(2, 6)]
    let opened := scratch scenario base
    fenced scenario base head writes (scratch scenario head) = false ∧
      outputsOf (landed scenario (scratch scenario head) opened (apply base writes) writes) =
        [5, 50] ∧
      outputsOf (scratch scenario (apply head writes)) = [6, 60] := by
  decide

/-- An undo that keeps the state as it was, where the commit it passes
replaced an output, leaves the later output at the earlier head. -/
theorem moving_without_the_delta_leaves_a_stale_output :
    let before := scratch scenario (inputsOf 1 7 5)
    let after := scratch scenario (inputsOf 1 9 5)
    outputsOf (backward (fun _ => none) after) = [9, 90] ∧
      outputsOf (backward (capture before after) after) = [7, 70] ∧ outputsOf before = [7, 70] := by
  decide

/-- One row of the vector as a route over the home it runs in. A merge, pick
or revert of the scenario meets no conflict. -/
def routeOf (h : Home) (route b x y : Nat) : Option Op :=
  match route with
  | 0 => some (.commit b [(x, y)] true)
  | 1 => some (.fork b x)
  | 2 => (h.branches x).map fun br => .replay b y br.head (fun _ => false) true
  | 3 => some (.replay b (h.commits x).parent x (fun _ => false) true)
  | 4 => some (.replay b x (h.commits x).parent (fun _ => false) true)
  | 5 => some (.rebase b x [(2, y)] true)
  | 6 => (h.branches x).map fun br => .fastForward b x br.head
  | 7 => some (.undo b)
  | 8 => some (.redo b x)
  | 9 => some (.forget b)
  | 10 => some (.delete b)
  | _ => none

/-- The head and stored outputs of a branch, zero where it is gone. -/
def shown (h : Home) (b : Nat) : List Nat :=
  match h.branches b with
  | some br => br.head :: [(h.commits br.head).outputs 0, (h.commits br.head).outputs 1]
  | none => [0, 0, 0]

def conforms : Home → List Nat → Bool
  | _, [] => true
  | h, route :: b :: x :: y :: head :: chosen :: scaled :: rest =>
    match routeOf h route b x y with
    | some op =>
      let after := step scenario [0, 1, 2] h op
      shown after b == [head, chosen, scaled] && conforms after rest
    | none => false
  | _, _ => false

/-- Every route in turn over the scenario, seven numbers a row: the route, the
branch it moves, `a`, `b`, then the head, `chosen` and `scaled` it leaves that
branch with. Commits are numbered in the order they land. Routes: 0 writes
value `b` to input `a`; 1 forks from branch `a`; 2 merges branch `a`, whose
merge base is commit `b`; 3 picks commit `a`; 4 reverts commit `a`; 5 lands a
write of `b` to input 2 that opened at commit `a`; 6 fast-forwards to branch
`a`; 7 undoes; 8 redoes to commit `a`; 9 reopens; 10 deletes the branch. -/
def routeVector : List Nat := [
  0, 0, 0, 1, 1, 0, 0,
  0, 0, 1, 7, 2, 7, 70,
  1, 1, 0, 0, 2, 7, 70,
  0, 1, 2, 5, 3, 7, 70,
  0, 1, 0, 2, 4, 5, 50,
  0, 0, 1, 8, 5, 8, 80,
  2, 0, 1, 2, 6, 5, 50,
  7, 0, 0, 0, 5, 8, 80,
  8, 0, 6, 0, 6, 5, 50,
  4, 0, 4, 0, 7, 8, 80,
  0, 0, 1, 9, 8, 9, 90,
  5, 0, 7, 6, 9, 9, 90,
  0, 0, 0, 2, 10, 6, 60,
  5, 0, 9, 4, 10, 6, 60,
  1, 2, 0, 0, 10, 6, 60,
  0, 2, 2, 3, 11, 3, 30,
  6, 0, 2, 0, 11, 3, 30,
  9, 0, 0, 0, 11, 3, 30,
  7, 0, 0, 0, 10, 6, 60,
  3, 0, 11, 0, 12, 3, 30,
  10, 2, 0, 0, 0, 0, 0
]

theorem route_vector_conforms : conforms (genesis scenario) routeVector = true := by
  decide

end RouteWriteSets
