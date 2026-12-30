import ExecDeterminism
import StoppedAttempt

/- Assumptions & Code-Path Map

System guarantee
  producer_release_refines_serial: a settlement whose producers spend work it
  lent them releases what one worker running every callback in turn releases:
  the same outputs or the same first failure, and the same ledger. It holds
  for every amount a worker let a callback run ahead with and every bill kept
  from an earlier attempt. schedules_never_show compares two such settlements.
  stopped_release_publishes_nothing: a stop leaves the old head and stores
  nothing, and nothing_settles_after_a_stop. a_bill_is_spent_once: a bill taken up debits exactly what running
  its callback here would.

Modeled Rust paths
  crates/worth-exec/src/ordered.rs and crates/worth-exec/src/work.rs
  Attempt::holds_under, Work::adopt are Lending.choose, the run-ahead piece
  kept only if it fits what is left.
  crates/worth-exec/src/work/replay.rs Work::replay_cost is takes, which spends
  a whole record or none of it.
  crates/worth-signal/src/graph/reads/replay.rs and
  crates/worth-relational/src/derived/rehearsal.rs offer a record only beside
  the inputs it was worked out from, here Kept.generation.
  crates/worth-relational/src/schema/producer_reads/work.rs
  DerivedReads::leave_work ends a producer with the first stop its work met.
  crates/worth-relational/src/commit/settle.rs settles waves in order and
  crates/worth-relational/src/commit/seal.rs publishes only a settled attempt.

Assumptions
  A callback is a deterministic function of its inputs and of what its
  charges were told (Lending.Piece); an environment assumption stated by
  Work's documentation.
  honest: a kept bill of the present inputs was metered from this callback by
  work that refused it nothing. crates/worth-exec/src/work/replay.rs
  Work::record_cost drops the record of a refused or stopped run, and the
  replay compares the inputs. a_strangers_bill_is_wrong shows the hypothesis
  is needed, and the mutant that ignores the generation breaks the theorem.
  Cancellation is observed at any charge and leaves the same store as a
  ceiling; StoppedAttempt.stop_is_absorbing covers its order.

Unmodeled Rust paths
  How waves are chosen (OrderedSettlement), disclosure of a refusal
  (StoppedAttempt.report), the size and depth limits of a record, whose loss
  only runs a callback again, and the durable log behind the seal.

Rust witnesses:
  crates/worth-home/tests/suite/lent_work.rs::kept_bills_and_limits_replay_the_proved_settlement_vector
-/
namespace ProducerSettlement
open Lending

/-- What an earlier attempt kept of a producer: the inputs it was worked out
from, and what it spent, asked for and answered. -/
structure Kept where
  generation : Nat
  bill : Bill

/-- A producer's turn: what its callback does with the work it is lent, how
much more than is left a worker let it run ahead with, and what was kept. -/
structure Turn where
  callback : Piece
  ahead : Cost
  kept : Option Kept

/-- Whether the kept bill answers for the producer now. -/
def takes (now : Nat) (balance : Cost) (t : Turn) : Option Bill :=
  match t.kept with
  | some k => if k.generation == now && fits k.bill.asked balance then some k.bill else none
  | none => none

def settleTurn (now : Nat) (balance : Cost) (t : Turn) : Outcome :=
  match takes now balance t with
  | some bill => settle balance bill
  | none => choose balance (t.callback, t.ahead)

/-- One worker running the callback in its turn, and nothing kept. -/
def serialTurn (balance : Cost) (t : Turn) : Outcome :=
  serialPiece balance (t.callback, t.ahead)

/-- What the settlement holds for an outcome of the lent work. -/
def produced : Nat → StoppedAttempt.Produced
  | 0 => .refused 0
  | 1 | 2 => .stopped .budget
  | value + 3 => .value value

/-- Settles the turns in order until one stops. -/
def settleAll (turn : Cost → Turn → Outcome) (cap ledger : Cost) :
    List Turn → List StoppedAttempt.Produced × Cost
  | [] => ([], ledger)
  | t :: rest =>
    let out := turn (left cap ledger) t
    let paid := add ledger out.2
    match produced out.1 with
    | .stopped stop => ([.stopped stop], paid)
    | output =>
      let later := settleAll turn cap paid rest
      (output :: later.1, later.2)

/-- The head after the settlement, what it stored, and why it refused. -/
structure Release where
  head : Nat
  stored : List (Nat × Nat)
  failure : Option StoppedAttempt.Failure
  deriving DecidableEq

def release (old proposed : Nat) (outputs : List StoppedAttempt.Produced) : Release :=
  match StoppedAttempt.admission outputs with
  | some failure => ⟨old, [], some failure⟩
  | none => ⟨proposed, StoppedAttempt.capture outputs, none⟩

/-- A bill of the present inputs was metered from this very callback by work
that refused it nothing. A bill of other inputs may say anything. -/
def honest (now : Nat) (t : Turn) : Prop :=
  ∀ k, t.kept = some k → k.generation = now →
    ∃ cap, k.bill = meter cap (0,0) (0,0) t.callback ∧ fits k.bill.asked cap = true

/-- Work that refused a callback nothing meters what any other work that
would refuse it nothing does. -/
theorem unrefused_bill (p : Piece) (a b paid high : Cost)
    (first : fits (meter a paid high p).asked a) (second : fits (meter a paid high p).asked b) :
    meter b paid high p = meter a paid high p := by
  induction p generalizing paid high with
  | done => rfl
  | reserve d ok y n iy ineg =>
    simp only [meter] at first second ⊢
    split at first
    · rename_i granted
      simp only [granted, ↓reduceIte] at second ⊢
      have reach := covers _ _ _ _ _ second
      have same : (fits (add paid d) b && ok) = true := by
        simp [fits, peak, Nat.max_le] at reach granted ⊢
        exact ⟨by omega, granted.2⟩
      simp only [same, ↓reduceIte]
      exact iy _ _ first second
    · rename_i denied
      simp only [denied] at second ⊢
      have reach := covers _ _ _ _ _ first
      have same : ¬ (fits (add paid d) b && ok) = true := by
        simp [fits, peak, Nat.max_le] at reach denied ⊢
        intro _ _
        exact denied (by omega) (by omega)
      simp only [same]
      exact ineg _ _ first second

theorem serial_choice (balance : Cost) (s : Slot) : choose balance s = serialPiece balance s := by
  have run := lend_serial_equiv balance (0,0) [s]
  simp only [Lending.run, left, Nat.sub_zero, List.cons.injEq, Prod.mk.injEq, and_true] at run
  have spent : (choose balance s).2 = (serialPiece balance s).2 := by
    have := run.2
    simp only [add, Nat.zero_add] at this
    exact this
  exact Prod.ext run.1 spent

/-- A bill taken up is exactly what running the callback here would spend and
answer, however large the work it was first metered under. -/
theorem a_bill_is_spent_once (now : Nat) (balance : Cost) (t : Turn) (truthful : honest now t) :
    settleTurn now balance t = serialTurn balance t := by
  unfold settleTurn
  split
  · rename_i bill taken
    unfold takes at taken
    split at taken
    · rename_i k kept
      split at taken
      · rename_i fit
        simp only [Bool.and_eq_true, beq_iff_eq] at fit
        obtain ⟨cap, metered, whole⟩ := truthful k kept fit.1
        cases taken
        have fit := fit.2
        rw [metered] at whole fit ⊢
        rw [← unrefused_bill t.callback cap balance (0,0) (0,0) whole fit, prefix_once]
        simp [serialTurn, serialPiece]
      · cases taken
    · cases taken
  · exact serial_choice balance _

theorem settles_alike (now : Nat) (cap : Cost) (turns : List Turn)
    (truthful : ∀ t ∈ turns, honest now t) : ∀ ledger,
    settleAll (settleTurn now) cap ledger turns = settleAll serialTurn cap ledger turns := by
  induction turns with
  | nil => intro ledger; rfl
  | cons t rest ih =>
    intro ledger
    have here := a_bill_is_spent_once now (left cap ledger) t (truthful t (by simp))
    have later := ih fun u member => truthful u (List.mem_cons_of_mem _ member)
    simp only [settleAll, here, later]

/-- Whatever ran ahead and whatever was kept, the settlement releases what a
serial run releases and spends what it spends. -/
theorem producer_release_refines_serial (now old proposed : Nat) (cap ledger : Cost)
    (turns : List Turn) (truthful : ∀ t ∈ turns, honest now t) :
    let actual := settleAll (settleTurn now) cap ledger turns
    let serial := settleAll serialTurn cap ledger turns
    release old proposed actual.1 = release old proposed serial.1 ∧ actual.2 = serial.2 := by
  simp only [settles_alike now cap turns truthful ledger, and_self]

/-- Two settlements of the same callbacks answer and spend alike, however
their workers ran and whatever each had kept. -/
theorem schedules_never_show (now : Nat) (cap ledger : Cost) (a b : List Turn)
    (same : a.map Turn.callback = b.map Turn.callback)
    (ha : ∀ t ∈ a, honest now t) (hb : ∀ t ∈ b, honest now t) :
    settleAll (settleTurn now) cap ledger a = settleAll (settleTurn now) cap ledger b := by
  rw [settles_alike now cap a ha, settles_alike now cap b hb]
  clear ha hb
  induction a generalizing b ledger with
  | nil => cases b <;> simp_all
  | cons t rest ih =>
    cases b with
    | nil => simp at same
    | cons u more =>
      simp only [List.map_cons, List.cons.injEq] at same
      simp only [settleAll, serialTurn, serialPiece, same.1]
      rw [ih _ more same.2]

/-- A settlement that met a stop keeps the old head, stores nothing and names
the stop, even beside producers that refused before it. -/
theorem stopped_release_publishes_nothing (old proposed : Nat)
    (outputs : List StoppedAttempt.Produced) (stop : StoppedAttempt.Stop)
    (met : .stopped stop ∈ outputs) :
    ∃ first, release old proposed outputs = ⟨old, [], some (.stopped first)⟩ := by
  have found : ∃ first, outputs.findSome? StoppedAttempt.halt = some (.stopped first) := by
    induction outputs with
    | nil => cases met
    | cons output rest ih =>
      cases output <;> simp_all [List.findSome?_cons, StoppedAttempt.halt]
  obtain ⟨first, hfirst⟩ := found
  exact ⟨first, by simp [release, StoppedAttempt.admission, hfirst]⟩

/-- Producers after one that stopped are neither run nor charged for. -/
theorem nothing_settles_after_a_stop (turn : Cost → Turn → Outcome) (cap : Cost)
    (first rest : List Turn) (stop : StoppedAttempt.Stop) : ∀ ledger,
    .stopped stop ∈ (settleAll turn cap ledger first).1 →
    settleAll turn cap ledger (first ++ rest) = settleAll turn cap ledger first := by
  induction first with
  | nil => intro ledger met; cases met
  | cons t more ih =>
    intro ledger met
    simp only [List.cons_append, settleAll] at met ⊢
    cases h : produced (turn (left cap ledger) t).1 with
    | stopped halt => simp
    | value v => simp only [h] at met ⊢; rw [ih _ (by simpa using met)]
    | refused reason => simp only [h] at met ⊢; rw [ih _ (by simpa using met)]

/-! The settlement the Rust witness runs: two rows, each charging (3,4), then
lent to a meter that keeps two units and asks for three more and a hundred
bytes it does not keep. -/

def callback : Piece :=
  .reserve (3,4) true (.reserve (2,0) true
    (.reserve (3,100) false (.done none) (.done (some 7))) (.done (some 7))) (.done none)

/-- By what was kept: nothing, a bill of these inputs, or one of others. -/
def turn (kept : Nat) : Turn :=
  let own := meter (99,999) (0,0) (0,0) callback
  ⟨callback, (4,50), match kept with
    | 0 => none
    | 1 => some ⟨1, own⟩
    | _ => some ⟨0, ⟨(0,0), (0,0), some 8⟩⟩⟩

theorem turns_are_honest (kept : Nat) : honest 1 (turn kept) := by
  intro k held present
  unfold turn at held
  split at held
  · cases held
  · cases held
    exact ⟨(99,999), rfl, by decide⟩
  · cases held
    cases present

/-- The callbacks one worker runs: a turn reached and not taken up. -/
def callbacks (now : Nat) (cap ledger : Cost) : List Turn → Nat
  | [] => 0
  | t :: rest =>
    let balance := left cap ledger
    let out := settleTurn now balance t
    let ran := if (takes now balance t).isSome then 0 else 1
    match produced out.1 with
    | .stopped _ => ran
    | _ => ran + callbacks now cap (add ledger out.2) rest

-- Each row is what was kept, the ceilings, then how the settlement ended (0
-- landed, 2 stopped), what it spent, how many outputs it stored and how many
-- callbacks one worker ran.
def settlementVector : List (List Nat) := [
  [0,13,108,0,10,8,2,2],
  [0,12,108,2,10,8,0,2],
  [0,13,107,2,10,8,0,2],
  [0,6,108,2,5,4,0,1],
  [1,13,108,0,10,8,2,0],
  [1,12,108,2,10,8,0,1],
  [1,13,107,2,10,8,0,1],
  [1,6,108,2,5,4,0,1],
  [2,13,108,0,10,8,2,2],
  [2,12,108,2,10,8,0,2],
  [2,13,107,2,10,8,0,2],
  [2,6,108,2,5,4,0,1]
]
def settlementObservations : List (List Nat) :=
  [0, 1, 2].flatMap fun kept => [(13,108), (12,108), (13,107), (6,108)].map fun cap =>
    let turns := [turn kept, turn kept]
    let ended := settleAll (settleTurn 1) cap (0,0) turns
    let released := release 0 1 ended.1
    [kept, cap.1, cap.2, StoppedAttempt.code released.failure, ended.2.1, ended.2.2,
      released.stored.length, callbacks 1 cap (0,0) turns]
theorem settlement_vector : settlementObservations = settlementVector := by decide

/-- Without `honest` the theorem is false: a bill of other inputs passed off as
one of these answers for the callback it never ran. -/
theorem a_strangers_bill_is_wrong :
    settleTurn 0 (13,108) (turn 2) ≠ serialTurn (13,108) (turn 2) := by decide

end ProducerSettlement
