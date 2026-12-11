/- Assumptions & Code-Path Map

System guarantees
  map_ordered_serial_equiv and speculate_waves_serial_equiv preserve the
  state, first error and remaining work for arbitrary ordered waves and
  arbitrary sets of completed worker slots.

Modeled Rust paths under crates/worth-exec/src
  speculate.rs::speculate fills only the slot claimed by that worker. Each
  input flag says whether that attempt was available. Completion order,
  early stopping and inline fallback can leave any subset of slots empty.
  ordered.rs::Work::ordered_batch visits slots in input order. work.rs::
  Work::adopt debits the chosen attempt before apply and stops on its error.
  Rust adopts the first slot directly, since retrying it would use the
  identical base state and allowance even if a charge was refused.
  Work::speculate_ordered_waves divides the input into consecutive prefixes.
  Proving all divisions covers every readiness predicate, including singletons.
  Work::map_ordered has state-independent evaluation and appends its results.

Assumptions
  BudgetStable models work.rs::Attempt::holds_under. For deterministic
  callbacks observing charges only, no refused charge and total cost fitting
  the smaller balance preserve every charge answer (kernel/ceiling.rs,
  lemma_prefix_admission). Mutants skip the balance or refusal guard.
  Sound is the caller's obligation on successful observations along a real
  settled history. The conflict, stale error and replacement footprint
  mutants exercise ordered.rs. keys_sound and the two budget lemmas
  establish the contracts for the vector evaluators on arbitrary inputs.
  missing_conflict_changes_state witnesses
  what happens when a caller omits a dependency. The executable vectors
  reach successful reuse, conflicts, a budget stop and a stale error.

Unmodeled Rust paths
  Thread scheduling, unwind handling, external cancellation, byte and nested
  ceilings, saturation and critical-path span. The model uses natural work
  units and one ceiling. Error codes represent deterministic refusals. Rust
  tests in tests/suite/exec_vectors.rs replay this file through both APIs.
-/
namespace ExecDeterminism

structure Attempt (D P : Type) where
  answer : Except Nat (D × P)
  cost : Nat
  refused : Bool := false

structure Machine where
  S : Type
  I : Type
  D : Type
  P : Type
  eval : S → Nat → I → Attempt D P
  apply : S → D → S
  conflict : List P → P → Bool

-- An input paired with the presence of a speculative attempt for its index.
abbrev Slot (m : Machine) := m.I × Bool
abbrev Outcome (m : Machine) := Option Nat × m.S × Nat

def serial (m : Machine) (s : m.S) (left : Nat) : List (Slot m) → Outcome m
  | [] => (none, s, left)
  | (i, _) :: xs =>
    let a := m.eval s left i
    match a.answer with
    | .error e => (some e, s, left - a.cost)
    | .ok (d, _) => serial m (m.apply s d) (left - a.cost) xs

inductive History (m : Machine) (base : m.S) : m.S → List m.P → Prop
  | start : History m base base []
  | step {s ps i left d p} : History m base s ps →
      (m.eval s left i).answer = .ok (d, p) →
      History m base (m.apply s d) (ps ++ [p])

def BudgetStable (m : Machine) : Prop :=
  ∀ s cap left i, left ≤ cap → (m.eval s cap i).refused = false →
    (m.eval s cap i).cost ≤ left → m.eval s cap i = m.eval s left i

def Sound (m : Machine) : Prop :=
  ∀ base s ps cap i d p, History m base s ps →
    (m.eval base cap i).answer = .ok (d, p) → m.conflict ps p = false →
    m.eval base cap i = m.eval s cap i

def valid (m : Machine) (independent : Bool) (ps : List m.P) (a : Attempt m.D m.P) : Bool :=
  match a.answer with
  | .error _ => independent || ps.isEmpty
  | .ok (_, p) => !m.conflict ps p

def choose (m : Machine) (independent : Bool) (base : m.S) (cap : Nat)
    (s : m.S) (left : Nat) (ps : List m.P) (x : Slot m) : Attempt m.D m.P :=
  let a := m.eval base cap x.1
  if x.2 && !a.refused && decide (a.cost ≤ left) && valid m independent ps a
  then a else m.eval s left x.1

def settle (m : Machine) (independent : Bool) (base : m.S) (cap : Nat)
    (s : m.S) (left : Nat) (ps : List m.P) : List (Slot m) → Outcome m
  | [] => (none, s, left)
  | x :: xs =>
    let a := choose m independent base cap s left ps x
    match a.answer with
    | .error e => (some e, s, left - a.cost)
    | .ok (d, p) => settle m independent base cap (m.apply s d) (left - a.cost) (ps ++ [p]) xs

def Safe (m : Machine) (independent : Bool) : Prop :=
  ∀ base s ps cap i, History m base s ps →
    valid m independent ps (m.eval base cap i) = true → m.eval base cap i = m.eval s cap i

theorem choose_eq (m : Machine) (b : Bool) (budget : BudgetStable m) (safe : Safe m b)
    (base s : m.S) (cap left : Nat) (ps : List m.P) (x : Slot m)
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
    (base s : m.S) (cap left : Nat) (ps : List m.P) (xs : List (Slot m))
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
      rcases pair with ⟨d, p⟩
      exact ih _ _ _ (.step hist h) (Nat.le_trans (Nat.sub_le _ _) le)

def mapMachine {I D : Type} (f : Nat → I → Attempt D Unit) : Machine where
  S := List D
  I := I
  D := D
  P := Unit
  eval := fun _ => f
  apply := fun out d => out ++ [d]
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
    | ok pair => cases pair; exact ih _ _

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

-- A write to key i emits i on first use and 10+i on repeat. Key 4 also
-- requires key 3. Error 99 is the work ceiling and 98 a missing key.
def writeKey (s : List Nat) (left i : Nat) : Attempt Nat Nat :=
  if left < i then ⟨.error 99, 0, true⟩
  else if i == 4 && !s.contains 3 then ⟨.error 98, i, false⟩
  else
    let d := if s.contains i then 10 + i else i
    ⟨.ok (d, d), i, false⟩

abbrev keys : Machine where
  S := List Nat
  I := Nat
  D := Nat
  P := Nat
  eval := writeKey
  apply := fun s d => s ++ [d]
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
  | @step s ps i n d p _ answer ih =>
    have eq : d = p := by
      simp only [keys, writeKey] at answer
      split at answer
      · contradiction
      · split at answer
        · contradiction
        · simp at answer
          exact answer.1.symm.trans answer.2
    rw [eq, ih]
    simp [keys]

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
      by_cases four : i = 4 <;> by_cases repeatKey : i ∈ base <;> simp_all

def slots (xs : List Nat) := xs.map fun i => (i, true)

def observe (o : Option Nat × List Nat × Nat) : List Nat :=
  match o with
  | (none, s, n) => s ++ [0, n]
  | (some e, _, n) => [e, n]

def firstWave : List Nat := [1, 2, 1]
def secondWave : List Nat := [3, 2, 4]
def mapVector : List Nat := [1, 4, 1, 0, 3, 99, 2]
def waveVector : List Nat := [1, 2, 11, 3, 12, 4, 0, 2, 99, 1]

def mapObservations :=
  observe (settle (mapMachine square) true [] 7 [] 7 [] (slots firstWave)) ++
  observe (settle (mapMachine square) true [] 7 [] 7 [] (slots secondWave))

def waveObservations :=
  let groups := [slots firstWave, slots secondWave]
  observe (waves keys [] 15 groups) ++ observe (waves keys [] 10 groups)

theorem map_vector : mapObservations = mapVector := by decide
theorem wave_vector : waveObservations = waveVector := by decide

def blind : Machine := { keys with conflict := fun _ _ => false }

theorem missing_conflict_changes_state :
    observe (waves blind [] 7 [slots firstWave]) ≠ observe (serial blind [] 7 (slots firstWave)) := by
  decide

end ExecDeterminism
