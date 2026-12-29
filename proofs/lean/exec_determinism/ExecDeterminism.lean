/- Assumptions & Code-Path Map

System guarantees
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

Unmodeled Rust paths
  Thread scheduling, unwind handling, external cancellation, byte and nested
  ceilings, reentrant charges in apply, saturation and critical-path span.
  The model uses natural work units and one ceiling. Error codes represent deterministic refusals. Rust
  tests in crates/worth-exec/tests/suite/exec_vectors.rs replay this file through
  both APIs.

Rust witnesses:
  crates/worth-exec/tests/suite/exec_vectors.rs::hidden_refusals_replay_the_proved_decision_vector
  crates/worth-exec/tests/suite/exec_vectors.rs::ordered_maps_and_conflicting_waves_replay_the_proved_vectors
  crates/worth-query-host/tests/suite/edit_ordered/conformance.rs::lean_field_vector_observes_landed_writes_and_the_caught_read_fence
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
