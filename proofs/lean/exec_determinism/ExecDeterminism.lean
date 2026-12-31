/- Assumptions & Code-Path Map

System guarantees
  ExecDeterminism.ordered_work_replay_deterministic equates aggregate
  admission and the accepted ledger with a serial walk of any cost tree.
  parallel_span and peak_bytes cover the ordered fold in
  crates/worth-exec/src/work/replay.rs (MeasuredCost::walk, MeasuredCost::extend,
  Work::replay_cost) and crates/worth-exec/src/kernel/latch.rs. The environment supplies
  an eligible, dependency-validated record and no asynchronous stop.
  Scope limits apply anew. Loan events carry both the spent ledger and
  peak demand, from Reading::of_meter or Work::charge_recorded with
  a valid measured cost. Natural
  arithmetic excludes overflow (checked by Verus), recording caps,
  unwinds and worker scheduling. The tree vectors in crates/worth-exec/tests/suite/exec_vectors.rs
  witness exact, short and shifted prefixes. Mutants change span, peak,
  the shifted prefix, scope admission and the accepted debit.
  Lending.lend_serial_equiv compares every prefix of arbitrary reservation
  trees under any speculative surplus to direct, per-grant serial charging.
  crates/worth-exec/src/work.rs::Work::lend and Attempt::holds_under use
  peak demand in both dimensions. Lending.stable derives branch agreement
  from that bound. No read of a raw ceiling is in the piece language
  (tools/choke_audit/chokepoints.json, foreign-meter). A local denial can
  leave demand above spend. Mutants expose raw units, drop bytes, substitute
  spend at either check, reuse a static ceiling, double debit or omit errors.
  The caller reports honest cumulative reservations to Reading::of_meter.
  Unmodeled here: the CAD foreign-meter adapter seam arrives in Phase 20.
  Lending covers bounded natural units and bytes, without overflow,
  nested scopes, unwinds, external cancellation or reentrant host charges.
  The model excludes multiple loans in one item and mixing a loan with direct charges.
  The vectors replay both the ordered and serial policies at
  crates/worth-exec/tests/suite/exec_vectors.rs::ordered_loans_replay_every_meter_vector

  map_ordered_serial_equiv and speculate_waves_serial_equiv preserve the
  accepted prefix, first evaluation or stage error and remaining work for
  arbitrary ordered waves and arbitrary sets of completed worker slots.
  stopped_decision_never_admits: a callback whose reader refused any step
  decides nothing. The first refusal is the decision, whatever the callback
  does with it, and refused_only_by_the_reader is the converse.

Modeled Rust paths under crates/worth-exec/src
  crates/worth-exec/src/speculate.rs::speculate fills only the slot claimed by that
  worker. Each input flag says whether that attempt was available. Completion order,
  early stopping and inline fallback can leave any subset of slots empty.
  crates/worth-exec/src/ordered.rs::Work::ordered_batch visits slots in input order.
  crates/worth-exec/src/work.rs::Work::adopt debits the chosen attempt before apply
  and stops on its error. Rust adopts the first slot directly, since retrying it
  would use the identical base state and allowance even if a charge was refused.
  Work::speculate_ordered_waves divides the input into consecutive prefixes.
  Proving all divisions covers every readiness predicate, including singletons.
  Work::map_ordered has state-independent evaluation and appends its results.
  crates/worth-exec/src/ordered.rs::apply consumes the chosen proposal and
  observations. History records only its successful writes. On refusal the prefix
  in Outcome is ghost state: observe hides the entire candidate, as Rust returns
  only Err.
  Reader is any source of refusals: a spent budget, a stop or a failed read.
  crates/worth-exec/src/work.rs::Work::exceeded keeps the first, as do
  crates/worth-relational/src/schema/invariant/attempt.rs::Attempt and
  crates/worth-query-decl/src/invariant/attempt.rs::Fault. spending is
  Work::charge under one ceiling: a refused charge spends nothing, and a
  smaller one may fit after it. decisionVector replays it.

Assumptions
  BudgetStable models crates/worth-exec/src/work.rs::Attempt::holds_under. For
  deterministic callbacks observing charges only, no refused charge and total cost
  fitting the smaller balance preserve every charge answer
  (crates/worth-exec/src/kernel/ceiling.rs, lemma_prefix_admission). Mutants skip
  the balance or refusal guard. Sound assumes complete observations (including
  absence) and actual staged writes on each reachable history. The caller supplies
  deterministic evaluation and isolated staging. Mutants drop a negative read,
  substitute proposed or stale writes, reuse a stale error or swallow a stage
  refusal. keys_sound and the two budget lemmas establish the contracts for the
  vector evaluators on arbitrary inputs.
  missing_conflict_changes_state witnesses
  what happens when a caller omits a dependency. The executable vectors
  reach successful reuse, conflicts, a budget stop and a stale error.
  stageVector inserts into an empty range, forces a second retry on the
  replacement write and stops at a stage error before a later worker error.

  Field integration:
  crates/worth-query-host/src/write/ordered.rs::Draft::edit_ordered returns a
  refusal as data with its read key. Successful stages append their accepted
  observations. A refused stage carries its deciding key in the error. finishFields
  projects the observable candidate and fence:
  Tx field rollback discards all writes, including earlier accepted ones,
  but keeps these reads. A concurrent change of the deciding field conflicts
  at crates/worth-relational/src/commit/fence.rs::validate. Mutants leak writes or
  drop that last read. fieldVector reaches the retry chain and both the catch and
  success paths. The fixture uses a single present/empty flag per row (X), with a
  unique key per row, no budget limit and no derived fields. Authority, actual
  stamps and external commit scheduling are exercised only in Rust.

Unmodeled Rust paths for the earlier one-dimensional models
  Thread scheduling, unwind handling, external cancellation, byte and nested
  ceilings, reentrant charges in apply, saturation and critical-path span.
  The model uses natural work units and one ceiling. Error codes represent deterministic refusals. Rust
  tests in crates/worth-exec/tests/suite/exec_vectors.rs replay this file through
  both APIs.

Rust witnesses:
  crates/worth-exec/tests/suite/exec_vectors.rs::hidden_refusals_replay_the_proved_decision_vector
  crates/worth-exec/tests/suite/exec_vectors.rs::ordered_maps_and_conflicting_waves_replay_the_proved_vectors
  crates/worth-query-open/tests/suite/edit_ordered/conformance.rs::lean_field_vector_observes_landed_writes_and_the_caught_read_fence
-/
namespace ExecDeterminism

structure Attempt (D R : Type) where
  answer : Except Nat (D × R)
  cost : Nat
  refused : Bool := false

structure Machine where
  S : Type
  I : Type
  D : Type
  R : Type
  W : Type
  eval : S → Nat → I → Attempt D R
  apply : S → D → R → Except Nat (S × W)
  conflict : List W → R → Bool

-- An input paired with the presence of a speculative attempt for its index.
abbrev Slot (m : Machine) := m.I × Bool
abbrev Outcome (m : Machine) := Option Nat × m.S × Nat

def serial (m : Machine) (s : m.S) (left : Nat) : List (Slot m) → Outcome m
  | [] => (none, s, left)
  | (i, _) :: xs =>
    let a := m.eval s left i
    match a.answer with
    | .error e => (some e, s, left - a.cost)
    | .ok (d, r) =>
      match m.apply s d r with
      | .error e => (some e, s, left - a.cost)
      | .ok (t, _) => serial m t (left - a.cost) xs

inductive History (m : Machine) (base : m.S) : m.S → List m.W → Prop
  | start : History m base base []
  | step {s ps i left d r t w} : History m base s ps →
      (m.eval s left i).answer = .ok (d, r) →
      m.apply s d r = .ok (t, w) →
      History m base t (ps ++ [w])

def BudgetStable (m : Machine) : Prop :=
  ∀ s cap left i, left ≤ cap → (m.eval s cap i).refused = false →
    (m.eval s cap i).cost ≤ left → m.eval s cap i = m.eval s left i

def Sound (m : Machine) : Prop :=
  ∀ base s ps cap i d p, History m base s ps →
    (m.eval base cap i).answer = .ok (d, p) → m.conflict ps p = false →
    m.eval base cap i = m.eval s cap i

def valid (m : Machine) (independent : Bool) (ps : List m.W) (a : Attempt m.D m.R) : Bool :=
  match a.answer with
  | .error _ => independent || ps.isEmpty
  | .ok (_, p) => !m.conflict ps p

def choose (m : Machine) (independent : Bool) (base : m.S) (cap : Nat)
    (s : m.S) (left : Nat) (ps : List m.W) (x : Slot m) : Attempt m.D m.R :=
  let a := m.eval base cap x.1
  if x.2 && !a.refused && decide (a.cost ≤ left) && valid m independent ps a
  then a else m.eval s left x.1

def settle (m : Machine) (independent : Bool) (base : m.S) (cap : Nat)
    (s : m.S) (left : Nat) (ps : List m.W) : List (Slot m) → Outcome m
  | [] => (none, s, left)
  | x :: xs =>
    let a := choose m independent base cap s left ps x
    match a.answer with
    | .error e => (some e, s, left - a.cost)
    | .ok (d, r) =>
      match m.apply s d r with
      | .error e => (some e, s, left - a.cost)
      | .ok (t, w) => settle m independent base cap t (left - a.cost) (ps ++ [w]) xs

def Safe (m : Machine) (independent : Bool) : Prop :=
  ∀ base s ps cap i, History m base s ps →
    valid m independent ps (m.eval base cap i) = true → m.eval base cap i = m.eval s cap i

theorem choose_eq (m : Machine) (b : Bool) (budget : BudgetStable m) (safe : Safe m b)
    (base s : m.S) (cap left : Nat) (ps : List m.W) (x : Slot m)
    (hist : History m base s ps) (le : left ≤ cap) :
    choose m b base cap s left ps x = m.eval s left x.1 := by
  unfold choose
  dsimp only
  split
  · next h =>
      simp only [Bool.and_eq_true, Bool.not_eq_true', decide_eq_true_eq] at h
      have same := safe base s ps cap x.1 hist h.2
      rw [same] at h ⊢
      exact budget s cap left x.1 le h.1.1.2 h.1.2
  · rfl

theorem settle_eq (m : Machine) (b : Bool) (budget : BudgetStable m) (safe : Safe m b)
    (base s : m.S) (cap left : Nat) (ps : List m.W) (xs : List (Slot m))
    (hist : History m base s ps) (le : left ≤ cap) :
    settle m b base cap s left ps xs = serial m s left xs := by
  induction xs generalizing s left ps with
  | nil => rfl
  | cons x xs ih =>
    rcases x with ⟨i, present⟩
    simp only [settle, serial, choose_eq m b budget safe base s cap left ps _ hist le]
    cases h : (m.eval s left i).answer with
    | error => rfl
    | ok pair =>
      rcases pair with ⟨d, r⟩
      dsimp only
      cases staged : m.apply s d r with
      | error => rfl
      | ok accepted =>
        cases accepted
        exact ih _ _ _ (.step hist h staged) (Nat.le_trans (Nat.sub_le _ _) le)

def mapMachine {I D : Type} (f : Nat → I → Attempt D Unit) : Machine where
  S := List D
  I := I
  D := D
  R := Unit
  W := Unit
  eval := fun _ => f
  apply := fun out d _ => .ok (out ++ [d], ())
  conflict := fun _ _ => false

theorem map_ordered_serial_equiv {I D : Type} (f : Nat → I → Attempt D Unit)
    (budget : BudgetStable (mapMachine f)) (cap : Nat) (xs : List (I × Bool)) :
    settle (mapMachine f) true [] cap [] cap [] xs = serial (mapMachine f) [] cap xs :=
  settle_eq _ _ budget (by intro base s ps n i _ _; rfl) _ _ _ _ _ _ .start (Nat.le_refl _)

theorem wave_safe (m : Machine) (sound : Sound m) : Safe m false := by
  intro base s ps cap i hist ok
  unfold valid at ok
  cases h : (m.eval base cap i).answer with
  | error e =>
    simp [h] at ok
    cases hist with
    | start => rfl
    | step => simp at ok
  | ok pair =>
    rcases pair with ⟨d,p⟩
    exact sound base s ps cap i d p hist h (by simpa [h] using ok)

def waves (m : Machine) (s : m.S) (left : Nat) : List (List (Slot m)) → Outcome m
  | [] => (none, s, left)
  | xs :: rest =>
    match settle m false s left s left [] xs with
    | (some e, t, n) => (some e, t, n)
    | (none, t, n) => waves m t n rest

theorem serial_append (m : Machine) (s : m.S) (left : Nat) (xs ys : List (Slot m)) :
    serial m s left (xs ++ ys) =
    match serial m s left xs with
    | (some e, t, n) => (some e, t, n)
    | (none, t, n) => serial m t n ys := by
  induction xs generalizing s left with
  | nil => rfl
  | cons x xs ih =>
    rcases x with ⟨i, present⟩
    simp only [List.cons_append, serial]
    cases (m.eval s left i).answer with
    | error => rfl
    | ok pair =>
      rcases pair with ⟨d, r⟩
      dsimp only
      cases m.apply s d r with
      | error => rfl
      | ok accepted => cases accepted; exact ih _ _

theorem speculate_waves_serial_equiv (m : Machine) (budget : BudgetStable m) (sound : Sound m)
    (s : m.S) (left : Nat) (groups : List (List (Slot m))) :
    waves m s left groups = serial m s left groups.flatten := by
  induction groups generalizing s left with
  | nil => rfl
  | cons xs rest ih =>
    rw [waves, List.flatten_cons, serial_append,
        settle_eq m false budget (wave_safe m sound) s s left left [] xs .start (Nat.le_refl _)]
    cases serial m s left xs with
    | mk err pair => cases pair; cases err <;> simp [ih]

-- Probe the singleton interval [i,i+1), even when empty. Key 4 also
-- requires key 3 (positive membership persists on this append-only state).
-- A repeat proposes 10+i. Stage redirects proposal 5 into interval 6
-- and refuses key 7. Errors 99/98/97 denote budget/missing key/stage.
def writeKey (s : List Nat) (left i : Nat) : Attempt Nat Nat :=
  if left < i then ⟨.error 99, 0, true⟩
  else if i == 4 && !s.contains 3 then ⟨.error 98, i, false⟩
  else
    let d := if s.contains i then 10 + i else i
    ⟨.ok (d, i), i, false⟩

abbrev keys : Machine where
  S := List Nat
  I := Nat
  D := Nat
  R := Nat
  W := Nat
  eval := writeKey
  apply := fun s d r =>
    if r == 7 then .error 97 else
      let w := if d == 5 then 6 else d
      .ok (s ++ [w], w)
  conflict := fun ps i => ps.contains i

def square (left i : Nat) : Attempt Nat Unit :=
  if left < i then ⟨.error 99, 0, true⟩ else ⟨.ok (i * i, ()), i, false⟩

theorem square_budget : BudgetStable (mapMachine square) := by
  intro s cap left i le ok fits
  change Nat at i
  simp only [mapMachine, square] at *
  by_cases h : cap < i
  · simp [h] at ok
  · simp [h] at fits
    simp [h, Nat.not_lt.mpr fits]

theorem keys_budget : BudgetStable keys := by
  intro s cap left i le ok fits
  change Nat at i
  simp only [keys, writeKey] at *
  by_cases h : cap < i
  · simp [h] at ok
  · rw [ite_eq_right h] at fits
    have fits' : i ≤ left := by split at fits <;> exact fits
    rw [ite_eq_right h, ite_eq_right (Nat.not_lt.mpr fits')]

theorem key_history {base s ps} (h : History keys base s ps) :
    s = List.append (α := Nat) base ps := by
  induction h with
  | start => simp
  | @step s ps i n d r t w _ _ staged ih =>
    simp only [keys] at staged
    split at staged
    · contradiction
    · simp only [Except.ok.injEq, Prod.mk.injEq] at staged
      rw [← staged.1, ← staged.2, ih]
      simp

theorem keys_sound : Sound keys := by
  intro base s ps cap i d p hist ok clear
  rw [key_history hist]
  simp only [keys, writeKey] at ok clear ⊢
  split at ok
  · contradiction
  · split at ok
    · contradiction
    · simp only [Except.ok.injEq, Prod.mk.injEq] at ok
      rw [← ok.2] at clear
      clear ok
      by_cases four : i = 4 <;> by_cases repeatKey : i ∈ base <;> simp_all

def slots (xs : List Nat) := xs.map fun i => (i, true)

def observe (o : Option Nat × List Nat × Nat) : List Nat :=
  match o with
  | (none, s, n) => s ++ [0, n]
  | (some e, _, n) => [e, n]

def firstWave : List Nat := [1, 2, 1]
def secondWave : List Nat := [3, 2, 4]
def insertionWave : List Nat := [5, 6, 16]
def refusalWave : List Nat := [5, 6, 7, 4]
def stageVector : List Nat := [6, 16, 26, 0, 0, 97, 9]
def mapVector : List Nat := [1, 4, 1, 0, 3, 99, 2]
def waveVector : List Nat := [1, 2, 11, 3, 12, 4, 0, 2, 99, 1]

def mapObservations :=
  observe (settle (mapMachine square) true [] 7 [] 7 [] (slots firstWave)) ++
  observe (settle (mapMachine square) true [] 7 [] 7 [] (slots secondWave))

def waveObservations :=
  let groups := [slots firstWave, slots secondWave]
  observe (waves keys [] 15 groups) ++ observe (waves keys [] 10 groups)

def stageObservations :=
  observe (waves keys [] 27 [slots insertionWave]) ++
  observe (waves keys [] 27 [slots refusalWave])

theorem stage_vector : stageObservations = stageVector := by decide
theorem map_vector : mapObservations = mapVector := by decide
theorem wave_vector : waveObservations = waveVector := by decide

def blind : Machine := { keys with conflict := fun _ _ => false }

theorem missing_conflict_changes_state :
    observe (waves blind [] 7 [slots firstWave]) ≠ observe (serial blind [] 7 (slots firstWave)) := by
  decide

-- The key history is the set of marked rows. The second list is a ghost
-- ledger of reads seen by the action, invisible to the evaluator.
abbrev Fields := List Nat × List Nat

abbrev fields : Machine where
  S := Fields
  I := Nat
  D := Option Nat
  R := Nat
  W := Nat
  eval := fun s _ i =>
    let proposal := if s.1.contains i then some (10+i) else if i == 7 then none else some i
    ⟨.ok (proposal, i), 0, false⟩
  apply := fun s d r =>
    match d with
    | none => .error r
    | some n =>
      let target := if n == 5 then 6 else n
      .ok ((s.1 ++ [target], s.2 ++ [r]), target)
  conflict := fun ps i => ps.contains i

theorem fields_budget : BudgetStable fields := by
  intro _ _ _ _ _ _ _
  rfl

theorem fields_sound : Sound fields := by
  have history : ∀ {base s ps}, History fields base s ps →
      s.1 = List.append (α := Nat) base.1 ps := by
    intro base s ps hist
    induction hist with
    | start => simp
    | @step s ps i n d r t w _ _ applied ih =>
      cases d <;> simp [fields] at applied
      rw [← applied.1, ← applied.2, ih]
      simp
  intro base s ps cap i d p hist ok clear
  simp only [fields, Except.ok.injEq, Prod.mk.injEq] at ok clear ⊢
  rw [← ok.2] at clear
  rw [history hist]
  simp_all

def finishFields (base : Fields) (o : Outcome fields) : Fields :=
  match o with
  | (none, s, _) => s
  | (some key, s, _) => (base.1, s.2 ++ [key])

theorem caught_fields (base prior : Fields) (key left : Nat) :
    finishFields base (some key, prior, left) = (base.1, prior.2 ++ [key]) := by rfl

theorem ordered_fields (base : Fields) (groups : List (List (Slot fields))) :
    finishFields base (waves fields base 0 groups) =
      finishFields base (serial fields base 0 groups.flatten) := by
  rw [speculate_waves_serial_equiv fields fields_budget fields_sound]

def fieldObservations : List Nat :=
  let run := fun xs => finishFields ([], []) (waves fields ([], []) 0 [slots xs])
  let ok := run insertionWave
  let caught := run refusalWave
  ok.1 ++ [0] ++ caught.1 ++ [0] ++ caught.2

def fieldVector : List Nat := [6, 16, 26, 0, 0, 5, 6, 7]
theorem field_vector : fieldObservations = fieldVector := by decide

/-- Any source of refusals a callback steps through. -/
structure Reader where
  S : Type
  Op : Type
  E : Type
  ask : S → Op → Option E × S

/-- Any callback: after each step it goes on however it likes. -/
inductive Callback (r : Reader) (A : Type) where
  | says (answer : A)
  | step (op : r.Op) (next : Option r.E → Callback r A)

/-- What the reader refused while the callback ran, in order. -/
def refusals (r : Reader) {A : Type} : Callback r A → r.S → List r.E × A × r.S
  | .says answer, s => ([], answer, s)
  | .step op next, s =>
    let asked := r.ask s op
    let rest := refusals r (next asked.1) asked.2
    (asked.1.toList ++ rest.1, rest.2)

/-- The decision as the platform takes it, over the one refusal it keeps. -/
def decision (r : Reader) {A : Type} : Callback r A → r.S → Option r.E → Except r.E A
  | .says answer, _, kept =>
    match kept with
    | some refusal => .error refusal
    | none => .ok answer
  | .step op next, s, kept =>
    let asked := r.ask s op
    decision r (next asked.1) asked.2 (kept.or asked.1)

theorem decision_keeps_the_first (r : Reader) {A : Type} (c : Callback r A) :
    ∀ (s : r.S) (kept : Option r.E),
      decision r c s kept =
        match kept.or (refusals r c s).1.head? with
        | some refusal => .error refusal
        | none => .ok (refusals r c s).2.1 := by
  induction c with
  | says answer => intro s kept; cases kept <;> simp [decision, refusals]
  | step op next ih =>
    intro s kept
    simp only [decision, refusals, ih, Option.or_assoc]
    cases (r.ask s op).1 <;> simp

theorem stopped_decision_never_admits (r : Reader) {A : Type} (c : Callback r A) (s : r.S)
    (first : r.E) (later : List r.E) (refused : (refusals r c s).1 = first :: later) :
    decision r c s none = .error first := by
  simp [decision_keeps_the_first, refused]

theorem refused_only_by_the_reader (r : Reader) {A : Type} (c : Callback r A) (s : r.S)
    (heard : (refusals r c s).1 = []) :
    decision r c s none = .ok (refusals r c s).2.1 := by
  simp [decision_keeps_the_first, heard]

def spending : Reader where
  S := Nat
  Op := Nat
  E := Nat
  ask left units := if units ≤ left then (none, left - units) else (some 99, left)

/-- Charges in turn, drops every refusal, and passes. -/
def swallows : List Nat → Callback spending Nat
  | [] => .says 0
  | units :: rest => .step units fun _ => swallows rest

/-- Each script's charges under a ceiling of 5, ended by a 0. -/
def chargeVector : List Nat := [2, 3, 0, 6, 0, 6, 1, 0, 2, 4, 3, 0]
/-- What each script's decision is, 99 for the stop, and what is left. -/
def decisionVector : List Nat := [0, 0, 99, 5, 99, 4, 99, 0]

def scripts : List Nat → List Nat → List (List Nat)
  | _, [] => []
  | script, 0 :: rest => script :: scripts [] rest
  | script, units :: rest => scripts (script ++ [units]) rest

def decisionObservations : List Nat :=
  (scripts [] chargeVector).flatMap fun script =>
    [match decision spending (swallows script) (5 : Nat) none with
      | .error stop => stop
      | .ok answer => answer,
      (refusals spending (swallows script) (5 : Nat)).2.2]

theorem decision_vector : decisionObservations = decisionVector := by decide

end ExecDeterminism

namespace Lending

abbrev Cost := Nat × Nat
def add (a b : Cost) : Cost := (a.1 + b.1, a.2 + b.2)
def left (a b : Cost) : Cost := (a.1 - b.1, a.2 - b.2)
def peak (a b : Cost) : Cost := (max a.1 b.1, max a.2 b.2)
def fits (a b : Cost) : Bool := decide (a.1 ≤ b.1 ∧ a.2 ≤ b.2)

/-- A finite decision tree. The local meter may deny even a fitting request.
    Identical continuations ignore a denial. None is a piece's own error. -/
inductive Piece where
  | done (value : Option Nat)
  | reserve (delta : Cost) (localOK : Bool) (yes no : Piece)

structure Bill where
  spent : Cost
  asked : Cost
  answer : Option Nat

def meter (cap paid high : Cost) : Piece → Bill
  | .done value => ⟨paid, high, value⟩
  | .reserve d ok yes no =>
    let q := add paid d
    let h := peak high q
    if fits q cap && ok then meter cap q h yes else meter cap paid h no

theorem covers (p : Piece) (cap paid high limit : Cost)
    (h : fits (meter cap paid high p).asked limit) : fits high limit := by
  induction p generalizing paid high with
  | done => simpa [meter] using h
  | reserve d ok y n iy ineg =>
    simp only [meter] at h
    split at h
    · have a := iy _ _ h
      simp [fits, peak, Nat.max_le] at a ⊢
      omega
    · have a := ineg _ _ h
      simp [fits, peak, Nat.max_le] at a ⊢
      omega

/-- A fitting peak forces the same branch at every reservation, including
    local refusals. No assumption about the result of a successful piece. -/
theorem stable {α : Type} (observe : Bill → α) (p : Piece) (big small paid high : Cost)
    (le : fits small big) (h : fits (meter big paid high p).asked small) :
    observe (meter big paid high p) = observe (meter small paid high p) := by
  induction p generalizing paid high with
  | done => simp [meter]
  | reserve d ok y n iy ineg =>
    simp only [meter] at h ⊢
    split at h
    · rename_i granted
      have a := covers _ _ _ _ _ h
      have same : (fits (add paid d) small && ok) = true := by
        simp [fits, peak, Nat.max_le] at a granted ⊢
        exact ⟨by omega, granted.2⟩
      simp only [granted, same, ↓reduceIte]
      exact iy _ _ h
    · rename_i denied
      have same : ¬ (fits (add paid d) small && ok) = true := by
        simp [fits] at le denied ⊢
        intro hu hb
        exact denied (by omega) (by omega)
      simp only [denied, same]
      exact ineg _ _ h

-- Serial oracle sees every request separately, remembers each exceeded
-- dimension, and charges each grant immediately. Work takes precedence.
abbrev Outcome := Nat × Cost
def result (units bytes : Bool) (v : Option Nat) : Nat :=
  if units then 1 else if bytes then 2 else v.map (· + 3) |>.getD 0

def direct (cap paid : Cost) (units bytes : Bool) : Piece → Outcome
  | .done v => (result units bytes v, paid)
  | .reserve d ok yes no =>
    let q := add paid d
    let u := units || decide (q.1 > cap.1)
    let b := bytes || decide (q.2 > cap.2)
    if fits q cap && ok then direct cap q u b yes else direct cap paid u b no

def settle (cap : Cost) (bill : Bill) : Outcome :=
  let demand := bill.asked
  let debit := bill.spent
  (result (decide (demand.1 > cap.1)) (decide (demand.2 > cap.2)) bill.answer, debit)

theorem prefix_once (p : Piece) (cap paid high : Cost) :
    settle cap (meter cap paid high p) =
    direct cap paid (decide (high.1 > cap.1)) (decide (high.2 > cap.2)) p := by
  induction p generalizing paid high with
  | done => simp [settle, meter, direct]
  | reserve d ok y n iy ineg =>
    simp only [meter, direct]
    split
    · rw [iy]
      simp [peak, show ∀ a b c : Nat, (a < max b c) ↔ (a < b ∨ a < c) from by intros; omega]
    · rw [ineg]
      simp [peak, show ∀ a b c : Nat, (a < max b c) ↔ (a < b ∨ a < c) from by intros; omega]

theorem reuse (bill : Bill) (b extra : Cost) (fit : fits bill.asked b) :
    settle (add b extra) bill = settle b bill := by
  simp [fits] at fit
  simp [settle, add, Nat.not_lt.mpr fit.1, Nat.not_lt.mpr fit.2,
    show ¬ b.1 + extra.1 < bill.asked.1 by omega,
    show ¬ b.2 + extra.2 < bill.asked.2 by omega]

abbrev Slot := Piece × Cost
def choose (balance : Cost) (s : Slot) : Outcome :=
  let wide := add balance s.2
  let attempt := meter wide (0,0) (0,0) s.1
  if fits attempt.asked balance then settle wide attempt
  else settle balance (meter balance (0,0) (0,0) s.1)

def serialPiece (balance : Cost) (s : Slot) : Outcome :=
  direct balance (0,0) false false s.1

-- Every output contains the cumulative ledger at that boundary.
def run (eval : Cost → Slot → Outcome) (cap ledger : Cost) : List Slot → List Outcome
  | [] => []
  | s :: rest =>
    let out := eval (left cap ledger) s
    let next := add ledger out.2
    (out.1, next) :: run eval cap next rest

theorem lend_serial_equiv (cap ledger : Cost) (schedule : List Slot) :
    run choose cap ledger schedule = run serialPiece cap ledger schedule := by
  have one (b : Cost) (s : Slot) : choose b s = serialPiece b s := by
    simp only [choose, serialPiece]
    split
    · rename_i fit
      rw [reuse _ b s.2 fit, stable (settle b) s.1 (add b s.2) b _ _ (by simp [fits, add]) fit]
      simp [prefix_once]
    · simp [prefix_once]
  induction schedule generalizing ledger with
  | nil => simp [run]
  | cons s rest ih => simp only [run, one, ih]

-- A row holds the cap, first piece debit, terminal code (0 is error),
-- expected second outcome and cumulative ledger, then reservation triples
-- (units, bytes, local permission). Denials are deliberately ignored.
def lendVectors : List (List Nat) := [
  [5,8,2,1,3,3,5,8, 3,7,1],
  [5,8,2,1,3,1,3,3, 1,2,1, 3,1,1],
  [5,8,2,1,3,2,3,2, 1,1,1, 0,7,1],
  [5,8,2,1,0,0,4,4, 2,3,1],
  [5,8,2,1,3,1,2,1, 4,0,0],
  [5,8,2,1,3,2,2,1, 0,8,0],
  [5,8,2,1,0,0,2,1, 3,7,0],
  [5,8,2,1,3,1,5,8, 4,0,1, 3,7,1],
  [5,8,2,1,3,3,2,1]
]

def script (code : Nat) : List Nat → Piece
  | u :: b :: ok :: rest =>
    let more := script code rest
    .reserve (u,b) (ok == 1) more more
  | _ => .done (if code == 0 then none else some (code - 3))

def replay : List Nat → Bool
  | u :: b :: x :: y :: code :: expected :: total :: bytes :: requests =>
    let first := script 3 [x,y,1]
    decide (run choose (u,b) (0,0) [(first,(0,0)), (script code requests,(x,y))] =
      [(3,(x,y)), (expected,(total,bytes))])
  | _ => false

theorem lend_vectors : lendVectors.all replay = true := by decide

end Lending

namespace ExecDeterminism
open Lending

/-- An ordered level is a binary fold of siblings in input order.
    Sequence adds spans, even when the subtrees contain ordered levels. -/
inductive Events where
  | checkpoint
  | debit (cost : Cost)
  | loan (paid demand : Cost)
  | scope (limit : Cost) (body : Events)
  | join (parallel : Bool) (lhs rhs : Events)

structure Totals where
  paid : Cost
  span : Nat
  high : Cost
  valid : Bool
  deriving DecidableEq

def combine (parallel : Bool) (l r : Totals) : Totals :=
  ⟨add l.paid r.paid, if parallel then max l.span r.span else l.span + r.span,
   peak l.high (add l.paid r.high), l.valid && r.valid⟩

def summarize : Events → Totals
  | .checkpoint => ⟨(0,0), 0, (0,0), true⟩
  | .debit c => ⟨c, c.1, c, true⟩
  | .loan c q => ⟨c, c.1, q, fits c q⟩
  | .scope limit body =>
    let s := summarize body
    {s with valid := s.valid && fits s.high limit}
  | .join par l r => combine par (summarize l) (summarize r)

def holdsUnder (limit prior : Cost) (s : Totals) : Bool :=
  s.valid && fits (add prior s.high) limit

/-- Serial input order determines the debit. The tree alone determines
    the critical path, independently of which workers evaluated it. -/
def directLedger : Events → Cost × Nat
  | .checkpoint => ((0,0),0)
  | .debit c | .loan c _ => (c,c.1)
  | .scope _ body => directLedger body
  | .join par l r =>
    let a := directLedger l
    let b := directLedger r
    (add a.1 b.1, if par then max a.2 b.2 else a.2 + b.2)

theorem ledger_equiv (t : Events) :
    ((summarize t).paid, (summarize t).span) = directLedger t := by
  induction t with
  | checkpoint | debit | loan => rfl
  | scope _ _ ih => exact ih
  | join _ _ _ il ir => simp only [directLedger, ← il, ← ir, summarize, combine]

/-- Direct admission visits every demand at its serial prefix. Nested
    limits start at zero, independently of the enclosing prefix. -/
def serialFits (limit prior : Cost) : Events → Bool
  | .checkpoint => fits prior limit
  | .debit c => fits (add prior c) limit
  | .loan c q => fits c q && fits (add prior q) limit
  | .scope inner body => serialFits inner (0,0) body && serialFits limit prior body
  | .join _ l r => serialFits limit prior l &&
    serialFits limit (add prior (directLedger l).1) r

theorem prefix_equiv (tree : Events) (limit prior : Cost) :
    holdsUnder limit prior (summarize tree) = serialFits limit prior tree := by
  induction tree generalizing limit prior with
  | checkpoint | debit | loan => simp [summarize, holdsUnder, serialFits, add]
  | scope inner body ih =>
    rw [serialFits, ← ih, ← ih]
    simp [holdsUnder, summarize, add, Bool.and_assoc, Bool.and_left_comm]
  | join par l r il ir =>
    rw [serialFits, ← il, ← ir, ← ledger_equiv l]
    apply Bool.eq_iff_iff.mpr
    simp [holdsUnder, summarize, combine, Lending.fits, peak, add]
    constructor
    · rintro ⟨⟨hl,hr⟩,h⟩
      have bounds := of_decide_eq_true h
      exact ⟨⟨hl, decide_eq_true (by omega)⟩, hr, decide_eq_true (by omega)⟩
    · rintro ⟨⟨hl,h⟩,hr,h'⟩
      have a := of_decide_eq_true h
      have b := of_decide_eq_true h'
      exact ⟨⟨hl,hr⟩, decide_eq_true (by omega)⟩

/-- A miss preserves the prior ledger. A hit adds the whole debit once. -/
def adoptLedger (prior : Cost × Nat) (fits : Bool) (debit : Cost × Nat) : Cost × Nat :=
  if fits then (add prior.1 debit.1, prior.2 + debit.2) else prior

theorem ordered_work_replay_deterministic (tree : Events) (limit : Cost) (prior : Cost × Nat) :
    adoptLedger prior (holdsUnder limit prior.1 (summarize tree))
      ((summarize tree).paid, (summarize tree).span) =
    adoptLedger prior (serialFits limit prior.1 tree) (directLedger tree) := by
  rw [prefix_equiv, ledger_equiv]

theorem parallel_span (l r : Events) :
    let s := summarize (.join true l r)
    s.paid = add (summarize l).paid (summarize r).paid ∧
    s.span = max (summarize l).span (summarize r).span := by
  simp [summarize, combine]

theorem peak_bytes (l r : Events) (prior cap : Nat) :
    prior + (summarize (.join true l r)).high.2 ≤ cap ↔
      prior + (summarize l).high.2 ≤ cap ∧
      prior + (summarize l).paid.2 + (summarize r).high.2 ≤ cap := by
  simp only [summarize, combine, peak, add]
  omega

-- Each row gives work cap, byte cap, prior bytes, two child spans,
-- first bytes, loan spend, loan peak, then adoption and the final ledger.
def treeVectors : List (List Nat) := [
  [11,104,0,3,5,4,2,100,1,11,8,9],
  [11,103,0,3,5,4,2,100,0,2,2,0],
  [10,104,0,3,5,4,2,100,0,2,2,0],
  [11,104,1,3,5,4,2,100,0,2,2,1],
  [11,105,1,5,3,4,2,100,1,11,8,10],
  [9,12,2,3,3,2,5,6,1,9,6,12]
]

def replayTree : List Nat → Bool
  | [u,b,p,x,y,a,d,q,ok,w,s,m] =>
    let level := Events.join true (.debit (x,a)) (.loan (y,d) (y,q))
    let tree := Events.join false (.scope (8,104) level) (.join false .checkpoint (.debit (1,3)))
    let t := summarize tree
    let hit := holdsUnder (u,b) (2,p) t
    let ledger := adoptLedger ((2,p),2) hit (t.paid,t.span)
    let result := [if hit then 1 else 0, ledger.1.1, ledger.2, ledger.1.2]
    decide (result = [ok,w,s,m])
  | _ => false

theorem lend_vectors : treeVectors.all replayTree = true := by decide
end ExecDeterminism
