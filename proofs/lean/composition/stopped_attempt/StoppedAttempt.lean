/- Assumptions & Code-Path Map

System guarantee
  a_refusal_is_not_a_stop and first_hard_fault_survives separate a domain
  refusal from execution and storage faults. upstream_keeps_its_author and
  hidden_refusals_answer_alike require visibility of the refusing author.
  only_proved_can_pass excludes withheld, incomplete and negative answers.
  reference_stop: crates/worth-relational/src/commit/emissions/cohort.rs Pending::close and
  crates/worth-relational/src/commit/settle.rs settle_unsealed never release a stopped or refused
  candidate. The seal is the environment boundary. The early-publication
  mutant drops its acceptance check.
  crates/worth-query-open/tests/suite/keyed_outputs/reference_cancellation.rs::reference_stop_discards_private_claims_and_renewed_work_retries
  crates/worth-query-open/tests/suite/keyed_outputs/cyclic_references.rs::a_caught_peer_read_remains_fatal
  stop_is_absorbing: if a callback of a commit or preview was refused by the
  request's work, or could not read a row, the attempt answers that. No rule
  passes, no output is stored and nothing is published, for every way the
  callbacks may answer or go on. stopped_settlement_keeps_nothing adds that
  no rehearsal or live graph keeps one either, and no_stop_is_invented is the converse.
  stopped_job_answers_its_stop: a job whose work stopped answers the stop, and
  saves only demands that were refused nothing. heard_stop_ends_a_demand: a
  demand told of the request's stop answers one, typed or not.
  local_stops_never_end_a_job: a nested scope's stop and an unreadable row
  leave the job's own work running, so an untyped demand may fall back.
  lent_work_latches: a producer whose lent work met the request's stop settles
  to it, keeps nothing and publishes nothing, whatever it answers.
  adopted_equals_serial: a rehearsal taken up leaves what running its callback
  on this work would have, and is spent once.

Modeled Rust paths
  crates/worth-relational/src/kernel/refusal_verdict.rs::report_refusal
  selects a fault or checks the author before permitting decode.
  crates/worth-query-decl/src/verdict.rs::check projects completed evidence.
  crates/worth-exec/src/work.rs::Work::charge refuses without spending, the
  nested scope's ceiling first, and keeps the first stop of the request.
  crates/worth-exec/src/nested.rs::Work::nested narrows an outer scope.
  crates/worth-exec/src/refusals.rs::Refusals tells a demand that something
  was refused while it ran, as clean does here.
  crates/worth-relational/src/schema/invariant/attempt.rs::Attempt and
  crates/worth-query-decl/src/invariant/attempt.rs::Fault keep the first
  refusal of a rule, invariant or gate and conclude with it.
  crates/worth-relational/src/constraints/gate_reads.rs::decide_rows and
  RuleIndexes::decide hand out the same charge with and without lookups.
  crates/worth-signal/src/graph/reads.rs::Reads::finish and
  crates/worth-relational/src/schema/producer_reads/mod.rs::DerivedReads::evaluate
  do so for a producer. crates/worth-relational/src/derived/parts.rs gives a
  stopped output no encoding, and
  crates/worth-relational/src/commit/settle/materialize.rs ends the attempt.
  crates/worth-query-runtime/src/core/recipe/call.rs::ends_request, Call::stopped
  and Call::settled are ends, note and remembers for a demand, typed when its
  producer declares a refusal, and
  crates/worth-query-host/src/memo/answers/engine/run.rs saves only a clean one.
  crates/worth-relational/src/schema/producer_reads/work.rs lends a producer
  the settlement's work and ends with first_stop. A scope's stop passed on as
  the commit's is the platform's own refusal there, 0 here.
  crates/worth-exec/src/work/replay.rs::Work::replay_cost is adopt.
  crates/worth-query-host/src/read/job.rs::JobContext::check_stop ends a job.
  crates/worth-relational/src/commit/settle.rs::settle_unsealed settles a
  preview under its caller's work.

Assumptions
  The caller supplies the first refusal in publication order and the
  visibility predicate for one pinned view. Each author stands for a
  producer and subject pair, and for a keyed child also for the rows and the
  payload policy that disclose what it settles: an author is visible when all
  of them are. crates/worth-relational/src/commit/emissions/cohort.rs::Cohort::sees
  decides that, and
  crates/worth-query-open/tests/suite/refusal_audience/redaction.rs::a_failed_price_is_told_only_to_a_reader_of_both_ends_and_the_price
  drives it. Payloads remain opaque until Decode.
  A held or observed fault is one the reader may be told: always a stop of
  the request itself, and a storage fault only of an author it sees.
  crates/worth-relational/src/commit/emissions/cohort.rs::Cohort::latched
  holds back the rest, which are then judged as hidden refusals.
  crates/worth-home/tests/suite/refusal_authors.rs::a_hidden_storage_fault_is_not_told_apart_from_a_hidden_refusal
  Mutants invent a fault, replace the latch, relabel an upstream answer,
  authorize the reader instead, or accept undecided evidence.
  Callbacks are arbitrary deterministic continuations over what they were
  told. The trace definitions say what callbacks were refused without
  anything remembering it, so the theorems do not restate the platform's own
  bookkeeping. A request here has one work; a durable seal's is the root it
  issued. adopted_equals_serial takes a rehearsal of the same rows that no
  canceller disturbed: replay_cost observes the token at every checkpoint of
  the record, and the replay compares the rows first. A gate decides like a
  rule. Real readers may answer a kept refusal
  again without asking the work, and a cancelled nested scope answers the
  cancel for its callback; both are continuations covered here.

Unmodeled Rust paths
  Host materialization and status codecs, check aggregation (the Verus
  kernel and the Rust matrix cover aggregation), timeouts and worker panics.
  A demand saved by a leader for others,
  disclosure and the other reasons a demand is not kept. Speculative
  settlement, whose charges
  crates/worth-relational/tests/suite/producer_fences/ranked_waves/charges.rs
  compares with a serial run. Parallel sibling isolation, covered by the Rust memo witness.

Rust witnesses:
  crates/worth-home/tests/suite/refusal_authors.rs::a_refused_commit_replays_the_proved_refusal_vector
  crates/worth-query-decl/tests/suite/producer_refusals.rs::disclosed_checks_replay_the_proved_vector
  crates/worth-home/tests/suite/swallowed_stops.rs::hidden_overcharges_replay_the_proved_callback_vector
  crates/worth-home/tests/suite/lent_work.rs::handling_lent_work_replays_the_proved_vector
  crates/worth-query-open/tests/suite/bound_rules/read_faults.rs::a_hidden_failed_read_replays_the_proved_fault_vector
  crates/worth-query-open/tests/suite/memo_retirement/stopped_children/nested_refusals.rs::a_childs_refusal_replays_the_proved_memo_vector
  crates/worth-query-open/tests/suite/memo_retirement/stopped_children/nested_refusals.rs::competing_job_stops_keep_the_first
  crates/worth-relational/tests/suite/producer_fences/ranked_waves/charges.rs::a_cancelled_preview_settlement_replays_the_proved_vector
-/
namespace StoppedAttempt

/-- Why a callback's step was refused. -/
inductive Stop where
  | budget
  | cancelled
  | nested
  | unreadable
  deriving DecidableEq, Repr

/-- Whether the request itself stopped. A nested scope's stop is its own,
and an unreadable row says nothing about the request's work. -/
def ends : Stop → Bool
  | .budget | .cancelled => true
  | .nested | .unreadable => false

/-- What a callback says: a pass, a value or an answer, its own refusal, or
an error it was told and passes on. -/
inductive Answer where
  | yes (value : Nat)
  | no (reason : Nat)
  | failed (stop : Stop)
  deriving DecidableEq, Repr

/-- The request's work: what it spent, the ceilings of the request and of the
scope it runs in, how many more steps it takes before its canceller is seen,
the rows it cannot read, and the first stop that ended the request. -/
structure Work where
  spent : Nat := 0
  limit : Option Nat := none
  scope : Option Nat := none
  fuse : Option Nat := none
  torn : List Nat := []
  met : Option Stop := none
  deriving DecidableEq, Repr

def passes (ceiling : Option Nat) (total : Nat) : Bool :=
  ceiling.any (· < total)

def Work.charge (w : Work) (units : Nat) : Option Stop × Work :=
  if w.fuse = some 0 then (some .cancelled, { w with met := w.met.or (some .cancelled) })
  else
    let ticked := { w with fuse := w.fuse.map (· - 1) }
    if passes w.scope (w.spent + units) then (some .nested, ticked)
    else if passes w.limit (w.spent + units) then
      (some .budget, { ticked with met := w.met.or (some .budget) })
    else (none, { ticked with spent := w.spent + units })

def Work.read (w : Work) (row : Nat) : Option Stop :=
  if w.torn.contains row then some .unreadable else none

/-- The work of a nested scope of `units`, within the scope around it. -/
def Work.enter (w : Work) (units : Nat) : Work :=
  { w with scope := some (match w.scope with
      | some outer => min outer (w.spent + units)
      | none => w.spent + units) }

/-- Any callback at all. After each step it goes on however it likes from
what it was told, so it may swallow a refusal, try again, pass, or name a
violation. `within` opens a nested scope, and `asks typed child` demands a
memoized child. -/
inductive Call where
  | says (answer : Answer)
  | charge (units : Nat) (next : Option Stop → Call)
  | read (row : Nat) (next : Option Stop → Call)
  | within (units : Nat) (inner : Call) (next : Answer → Call)
  | asks (typed : Bool) (child : Call) (next : Except Stop Answer → Call)

/-- Who remembers what a callback was refused: the reader of a rule,
invariant, gate or producer, a memoized demand, or a job, whose work
remembers for it. -/
inductive Reader where
  | rule
  | demand (typed : Bool)
  | job
  deriving DecidableEq, Repr

/-- Whether a refusal is remembered. `heard` tells what a demand's own reads
and children refused from a charge its callback made elsewhere. -/
def remembers (reader : Reader) (heard : Bool) (stop : Stop) : Bool :=
  match reader with
  | .rule => stop != .nested
  | .demand typed => (heard && typed) || ends stop
  | .job => false

/-- A rule keeps its first refusal. A demand lets the request's own stop
replace a refusal its callback already handled. -/
def note (reader : Reader) (heard : Bool) (kept : Option Stop) : Option Stop → Option Stop
  | none => kept
  | some stop =>
    if remembers reader heard stop then
      if reader ≠ .rule ∧ ends stop ∧ ¬ kept.any ends then some stop else kept.or (some stop)
    else kept

/-- The remembered refusal is the decision; the answer counts without one.
Only a demand's caller is handed an error the callback passed on. -/
def conclude (reader : Reader) (kept : Option Stop) (answer : Answer) : Except Stop Answer :=
  match kept, answer with
  | some stop, _ => .error stop
  | none, .failed stop => if reader = .rule then .ok (.no 0) else .error stop
  | none, answer => .ok answer

def heardFrom : Except Stop Answer → Option Stop
  | .error stop => some stop
  | .ok _ => none

/-- A callback as the platform runs it, over what its reader remembers.
`clean` says that nothing was refused while it ran. -/
structure Ran where
  kept : Option Stop
  clean : Bool
  work : Work
  answer : Answer
  saved : List Answer

/-- The charge a reader passes on, `lookups` saying whether the scope
declared any. -/
def meter (_lookups : Bool) (w : Work) (units : Nat) : Option Stop × Work :=
  w.charge units

/-- What a demand that ran `clean` or not leaves for other requests. -/
def save (clean : Bool) (result : Except Stop Answer) : List Answer :=
  if clean then result.toOption.toList else []

def run (lookups : Bool) (reader : Reader) : Call → Work → Option Stop → Ran
  | .says answer, w, kept => ⟨kept, true, w, answer, []⟩
  | .charge units next, w, kept =>
    let step := meter lookups w units
    let rest := run lookups reader (next step.1) step.2 (note reader false kept step.1)
    { rest with clean := step.1.isNone && rest.clean }
  | .read row next, w, kept =>
    let fault := w.read row
    let rest := run lookups reader (next fault) w (note reader true kept fault)
    { rest with clean := fault.isNone && rest.clean }
  | .within units inner next, w, kept =>
    let piece := run lookups reader inner (w.enter units) kept
    let rest := run lookups reader (next piece.answer) { piece.work with scope := w.scope }
      piece.kept
    { rest with clean := piece.clean && rest.clean, saved := piece.saved ++ rest.saved }
  | .asks typed child next, w, kept =>
    let inner := run lookups (.demand typed) child w none
    let result := conclude (.demand typed) inner.kept inner.answer
    let rest := run lookups reader (next result) inner.work (note reader true kept (heardFrom result))
    { rest with
      clean := inner.clean && (heardFrom result).isNone && rest.clean
      saved := inner.saved ++ save inner.clean result ++ rest.saved }

/-- A producer's output as settlement holds it. -/
inductive Produced where
  | value (value : Nat)
  | refused (reason : Nat)
  | stopped (stop : Stop)
  deriving DecidableEq, Repr

def output : Except Stop Answer → Produced
  | .error stop => .stopped stop
  | .ok (.yes value) => .value value
  | .ok (.no reason) => .refused reason
  | .ok (.failed _) => .refused 0

/-- The stored tag and payload of an output, or none for one that never
settled. -/
def encode : Produced → Option (Nat × Nat)
  | .value value => some (0, value)
  | .refused reason => some (2, reason)
  | .stopped _ => none

/-- Keeps the outputs of a settlement, or none of them when one of them has
no encoding. -/
def capture (outputs : List Produced) : List (Nat × Nat) :=
  (outputs.mapM encode).getD []

/-- How a request ends, other than by landing. -/
inductive Failure where
  | stopped (stop : Stop)
  | refused (reason : Nat)
  deriving DecidableEq, Repr

/-- What a stopped output does to the settlement that met it. -/
def halt : Produced → Option Failure
  | .stopped stop => some (.stopped stop)
  | .value _ | .refused _ => none

/-- What a refused output does to the attempt once everything settled. -/
def refuse : Produced → Option Failure
  | .refused reason => some (.refused reason)
  | .value _ | .stopped _ => none

/-- Why settled outputs do not let the attempt go on to its rules. -/
def admission (outputs : List Produced) : Option Failure :=
  (outputs.findSome? halt).or (outputs.findSome? refuse)

structure Settled where
  outputs : List Produced
  work : Work

def settle : List Call → Work → Settled
  | [], w => ⟨[], w⟩
  | producer :: rest, w =>
    let ran := run true .rule producer w none
    let first := output (conclude .rule ran.kept ran.answer)
    match first with
    | .stopped _ => ⟨[first], ran.work⟩
    | .value _ | .refused _ =>
      let later := settle rest ran.work
      ⟨first :: later.outputs, later.work⟩

/-- Decides the rules in order. Each says whether its scope has lookups. -/
def decideAll : List (Bool × Call) → Work → Option Failure
  | [], _ => none
  | (lookups, rule) :: rest, w =>
    let ran := run lookups .rule rule w none
    match output (conclude .rule ran.kept ran.answer) with
    | .stopped stop => some (.stopped stop)
    | .refused reason => some (.refused reason)
    | .value _ => decideAll rest ran.work

/-- A commit or a preview: outputs to settle, then rules to decide. -/
structure Request where
  producers : List Call
  rules : List (Bool × Call)

/-- The work an attempt settles its outputs under, given the request's. -/
def settlementWork (w : Work) : Work := w

/-- Everything an attempt leaves behind. -/
structure Effects where
  failure : Option Failure
  passed : Bool
  kept : List (Nat × Nat)
  stored : List (Nat × Nat)
  published : Bool
  deriving DecidableEq, Repr

def attempt (request : Request) (w : Work) : Effects :=
  let settled := settle request.producers (settlementWork w)
  let kept := capture settled.outputs
  match admission settled.outputs with
  | some failure => ⟨some failure, false, kept, [], false⟩
  | none =>
    let decided := decideAll request.rules settled.work
    let landed := decided.isNone
    ⟨decided, landed, kept, if landed then kept else [], landed⟩

/-- A managed job: its answer, unless its work stopped, and what the demands
under it save for other requests. -/
def job (body : Call) (w : Work) : Except Stop Answer × List Answer :=
  let ran := run true .job body w none
  (conclude .job ran.work.met ran.answer, ran.saved)

/-! What callbacks were refused, told without anything remembering it. -/

/-- The refusals a callback was told of, in order, each with whether a demand
hears it, what it did to the work, and the demands under it that were
refused nothing. -/
structure Trace where
  told : List (Bool × Stop)
  refusals : List Stop
  charges : List Stop
  work : Work
  answer : Answer
  finished : List Answer

def tell (heard : Bool) (stop : Option Stop) : List (Bool × Stop) :=
  (stop.map (heard, ·)).toList

/-- What decides a callback told of `told`: for a rule its first refusal that
is no nested scope's own, for a demand the first stop of the request it
encountered, and for a typed demand else the first refusal it heard. -/
def deciding (reader : Reader) (told : List (Bool × Stop)) : Option Stop :=
  match reader with
  | .rule => (told.find? fun t => t.2 != .nested).map (·.2)
  | .demand typed =>
    ((told.find? fun t => ends t.2).or
      (if typed then told.find? (·.1) else none)).map (·.2)
  | .job => none

/-- Determine the child response directly from what it encountered. -/
def response (typed : Bool) (t : Trace) : Except Stop Answer :=
  match deciding (.demand typed) t.told with
  | some stop => .error stop
  | none => match t.answer with
    | .failed stop => .error stop
    | answer => .ok answer

/-- A save requires an empty refusal history and an actual answer. -/
def allowed (refusals : List Stop) (answer : Except Stop Answer) : List Answer :=
  match refusals, answer with
  | [], .ok value => [value]
  | _, _ => []

theorem response_correct (typed : Bool) (t : Trace) :
    conclude (.demand typed) (deciding (.demand typed) t.told) t.answer = response typed t := by
  unfold response
  cases deciding (.demand typed) t.told <;> cases t.answer <;> rfl

theorem save_correct (xs : List Stop) (r : Except Stop Answer) :
    save xs.isEmpty r = allowed xs r := by
  cases xs <;> cases r <;> rfl

def trace : Call → Work → Trace
  | .says answer, w => ⟨[], [], [], w, answer, []⟩
  | .charge units next, w =>
    let step := w.charge units
    let rest := trace (next step.1) step.2
    { rest with
      told := tell false step.1 ++ rest.told,
      refusals := step.1.toList ++ rest.refusals, charges := step.1.toList ++ rest.charges }
  | .read row next, w =>
    let rest := trace (next (w.read row)) w
    { rest with
      told := tell true (w.read row) ++ rest.told,
      refusals := (w.read row).toList ++ rest.refusals }
  | .within units inner next, w =>
    let piece := trace inner (w.enter units)
    let rest := trace (next piece.answer) { piece.work with scope := w.scope }
    { rest with
      told := piece.told ++ rest.told, refusals := piece.refusals ++ rest.refusals
      charges := piece.charges ++ rest.charges, finished := piece.finished ++ rest.finished }
  | .asks typed child next, w =>
    let inner := trace child w
    let result := response typed inner
    let failure := match result with | .error stop => some stop | .ok _ => none
    let rest := trace (next result) inner.work
    { rest with
      told := tell true failure ++ rest.told
      refusals := inner.refusals ++ failure.toList ++ rest.refusals
      charges := inner.charges ++ rest.charges
      finished := inner.finished ++ allowed inner.refusals result ++ rest.finished }

theorem empty_append (xs ys : List Stop) : (xs ++ ys).isEmpty = (xs.isEmpty && ys.isEmpty) := by
  cases xs <;> rfl

theorem empty_events (s : Option Stop) : s.toList.isEmpty = s.isNone := by cases s <;> rfl

theorem heard_response (r : Except Stop Answer) :
    heardFrom r = (match r with | .error stop => some stop | .ok _ => none) := by cases r <;> rfl

def noted (reader : Reader) (kept : Option Stop) (told : List (Bool × Stop)) : Option Stop :=
  told.foldl (fun kept t => note reader t.1 kept (some t.2)) kept

theorem noted_tell (reader : Reader) (heard : Bool) (kept stop : Option Stop)
    (rest : List (Bool × Stop)) :
    noted reader kept (tell heard stop ++ rest) = noted reader (note reader heard kept stop) rest := by
  cases stop <;> simp [noted, tell, note]

theorem rule_notes (told : List (Bool × Stop)) : ∀ kept,
    noted .rule kept told = kept.or (deciding .rule told) := by
  induction told with
  | nil => intro kept; simp [noted, deciding]
  | cons first rest ih =>
    intro kept
    have step : noted .rule kept (first :: rest) =
        noted .rule (note .rule first.1 kept (some first.2)) rest := rfl
    rw [step, ih]
    by_cases h : first.2 = .nested <;> cases kept <;>
      simp [note, remembers, deciding, h]

theorem demand_notes (typed : Bool) (told : List (Bool × Stop)) : ∀ kept,
    noted (.demand typed) kept told =
      if kept.any ends then kept
      else ((told.find? fun t => ends t.2).map (·.2)).or
        (kept.or (if typed then (told.find? (·.1)).map (·.2) else none)) := by
  induction told with
  | nil => intro kept; cases kept <;> simp [noted]
  | cons first rest ih =>
    intro kept
    have step : noted (.demand typed) kept (first :: rest) =
        noted (.demand typed) (note (.demand typed) first.1 kept (some first.2)) rest := rfl
    rw [step, ih]
    obtain ⟨heard, stop⟩ := first
    cases heard <;> cases typed <;> cases he : ends stop <;> cases kept with
      | none => simp [note, remembers, he]
      | some k => cases hk : ends k <;> simp [note, remembers, he, hk]

theorem notes_decide (typed : Bool) (told : List (Bool × Stop)) :
    noted (.demand typed) none told = deciding (.demand typed) told := by
  rw [demand_notes]
  cases typed <;> simp [deciding, Option.map_or]

theorem run_follows_trace (lookups : Bool) (c : Call) : ∀ (reader : Reader) (w : Work)
    (kept : Option Stop),
    run lookups reader c w kept =
      ⟨noted reader kept (trace c w).told, (trace c w).refusals.isEmpty, (trace c w).work,
        (trace c w).answer, (trace c w).finished⟩ := by
  induction c with
  | says answer => intro reader w kept; simp [run, trace, noted]
  | charge units next ih => intro reader w kept; simp only [run, trace, meter, ih, noted_tell, empty_append, empty_events]
  | read row next ih => intro reader w kept; simp only [run, trace, ih, noted_tell, empty_append, empty_events]
  | within units inner next ihInner ih =>
    intro reader w kept
    simp only [run, trace, ihInner, ih, noted, List.foldl_append, empty_append]
  | asks typed child next ihChild ih =>
    intro reader w kept
    simp only [run, trace, ihChild, ih, noted_tell, notes_decide, response_correct, save_correct,
      empty_append, empty_events, Bool.and_assoc, heard_response]

/-- The first raw refusal other than a local ceiling. Neither the
callback answer nor its encoding can change this observation. -/
def Trace.interrupted (t : Trace) : Option Stop :=
  (t.told.find? fun event => event.2 != .nested).map (·.2)

theorem rule_follows_trace (lookups : Bool) (c : Call) (w : Work) :
    output (conclude .rule (run lookups .rule c w none).kept (run lookups .rule c w none).answer) =
      (match (trace c w).interrupted with
       | some stop => .stopped stop
       | none => match (trace c w).answer with
         | .yes value => .value value
         | .no reason => .refused reason
         | .failed _ => .refused 0) ∧
      (run lookups .rule c w none).work = (trace c w).work := by
  rw [run_follows_trace, rule_notes]
  unfold Trace.interrupted deciding
  cases (trace c w).told.find? (fun event => event.2 != .nested) <;>
    cases (trace c w).answer <;> exact ⟨rfl, rfl⟩

theorem unencoded (outputs : List Produced) :
    ∀ stop, .stopped stop ∈ outputs → capture outputs = [] := by
  intro stop member
  have failed : outputs.mapM encode = none := by
    induction outputs with
    | nil => cases member
    | cons first rest ih =>
      rcases List.mem_cons.mp member with rfl | later
      · simp [List.mapM_cons, encode]
      · cases h : encode first <;> simp [List.mapM_cons, h, ih later]
  simp [capture, failed]

/-- How settling `producers` went, told from their traces alone: the refusal
that ended it, whether an output refused, and the work after it. -/
def settling : List Call → Work → Option Stop × Bool × Work
  | [], w => (none, false, w)
  | producer :: rest, w =>
    let t := trace producer w
    match t.interrupted with
    | some stop => (some stop, false, t.work)
    | none => match t.answer with
      | .yes _ => settling rest t.work
      | .no _ | .failed _ => let later := settling rest t.work; (later.1, true, later.2.2)

/-- The refusal that ended deciding `rules`, told from their traces alone. -/
def ruling : List (Bool × Call) → Work → Option Stop
  | [], _ => none
  | (_, rule) :: rest, w =>
    let t := trace rule w
    match t.interrupted with
    | some stop => some stop
    | none => match t.answer with
      | .yes _ => ruling rest t.work
      | .no _ | .failed _ => none

/-- The stop or unreadable row the attempt's callbacks were told of while it
ran, if any. -/
def interruption (request : Request) (w : Work) : Option Stop :=
  match settling request.producers w with
  | (some stop, _, _) => some stop
  | (none, true, _) => none
  | (none, false, later) => ruling request.rules later

theorem settle_follows_work (cs : List Call) : ∀ w,
    (settle cs w).work = (settling cs w).2.2 ∧
    (settle cs w).outputs.findSome? halt = (settling cs w).1.map .stopped ∧
    (∀ stop, (settling cs w).1 = some stop → .stopped stop ∈ (settle cs w).outputs) ∧
    ((settling cs w).1 = none →
      ((settle cs w).outputs.findSome? refuse).isSome = (settling cs w).2.1) := by
  induction cs with
  | nil => intro w; simp [settle, settling]
  | cons producer rest ih =>
    intro w
    obtain ⟨said, work⟩ := rule_follows_trace true producer w
    have next := ih (trace producer w).work
    simp only [settle, settling, said, work]
    cases h : (trace producer w).interrupted <;> cases a : (trace producer w).answer <;>
      simp_all [List.findSome?_cons, halt, refuse]

theorem decide_follows_work (rules : List (Bool × Call)) : ∀ w stop,
    decideAll rules w = some (.stopped stop) ↔ ruling rules w = some stop := by
  induction rules with
  | nil => intro w; simp [decideAll, ruling]
  | cons rule rest ih =>
    intro w stop
    obtain ⟨lookups, call⟩ := rule
    obtain ⟨said, work⟩ := rule_follows_trace lookups call w
    simp only [decideAll, ruling, said, work]
    cases h : (trace call w).interrupted <;> cases a : (trace call w).answer <;> simp_all

/-- If a callback of the attempt was refused by the request's work or could
not read a row, the attempt answers that. No rule passes, no output is stored
and nothing is published. The callbacks are arbitrary, so this holds whatever
they answer and however they go on after the refusal. -/
theorem stop_is_absorbing (request : Request) (w : Work) (stop : Stop)
    (met : interruption request w = some stop) :
    (attempt request w).failure = some (.stopped stop) ∧
    (attempt request w).passed = false ∧
    (attempt request w).stored = [] ∧
    (attempt request w).published = false := by
  obtain ⟨work, halted, -, refused⟩ := settle_follows_work request.producers w
  have decided := decide_follows_work request.rules (settling request.producers w).2.2 stop
  unfold interruption at met
  simp only [attempt, settlementWork, admission, halted, work]
  rcases h : settling request.producers w with ⟨_ | first, _ | _, later⟩ <;>
    cases f : (settle request.producers w).outputs.findSome? refuse <;> simp_all

/-- A stopped settlement leaves no output to reuse, not even as a refusal. -/
theorem stopped_settlement_keeps_nothing (request : Request) (w : Work) (stop : Stop)
    (met : (settling request.producers w).1 = some stop) :
    (attempt request w).kept = [] := by
  obtain ⟨-, halted, member, -⟩ := settle_follows_work request.producers w
  have empty := unencoded _ stop (member stop met)
  simp [attempt, settlementWork, admission, halted, met, empty]

/-- An attempt reports only a refusal its callbacks were told of: without
one, it lands or names a refusal a callback made. -/
theorem no_stop_is_invented (request : Request) (w : Work)
    (undisturbed : interruption request w = none) (stop : Stop) :
    (attempt request w).failure ≠ some (.stopped stop) := by
  obtain ⟨work, halted, -, refused⟩ := settle_follows_work request.producers w
  have decided := decide_follows_work request.rules (settling request.producers w).2.2 stop
  unfold interruption at undisturbed
  simp only [attempt, settlementWork, admission, halted, work]
  have named : ∀ failure, (settle request.producers w).outputs.findSome? refuse = some failure →
      failure ≠ .stopped stop := by
    intro failure found
    obtain ⟨output, -, said⟩ := List.exists_of_findSome?_eq_some found
    cases output <;> simp_all [refuse]
    rintro rfl; cases said
  rcases h : settling request.producers w with ⟨_ | first, _ | _, later⟩ <;>
    cases f : (settle request.producers w).outputs.findSome? refuse <;> simp_all

/-- The oracle scans actual charge refusals, including any from child demands.
A callback's own claimed error is not a charge. -/
def firstRequest (w : Work) (events : List Stop) : Option Stop :=
  w.met.or (events.find? fun s => s == .budget || s == .cancelled)

theorem charge_first (w : Work) (units : Nat) :
    (w.charge units).2.met = firstRequest w (w.charge units).1.toList := by
  unfold Work.charge firstRequest
  dsimp only
  (repeat' split) <;> simp

theorem trace_first (c : Call) : ∀ w, (trace c w).work.met = firstRequest w (trace c w).charges := by
  induction c with
  | says answer => intro w; simp [trace, firstRequest]
  | read row next ih => intro w; exact ih _ _
  | charge units next ih =>
    intro w
    simp only [trace, ih, firstRequest, charge_first, List.find?_append, Option.or_assoc]
  | within units inner next ihInner ih =>
    intro w
    simp only [trace, ih, firstRequest, ihInner, List.find?_append, Option.or_assoc]
    rfl
  | asks typed child next ihChild ih =>
    intro w
    simp only [trace, ih, firstRequest, ihChild, List.find?_append, Option.or_assoc]

/-- If a job's work stopped, the job answers that stop whatever its callbacks
made of it, and the demands under it save only what was worked out without a
refusal. -/
theorem stopped_job_answers_its_stop (body : Call) (w : Work) (stop : Stop)
    (met : firstRequest w (trace body w).charges = some stop) :
    job body w = (.error stop, (trace body w).finished) := by
  simp [job, run_follows_trace, trace_first, met, conclude]

/-- A demand that heard the request stop answers a stop of the request, typed
or not, whatever its callback answers. -/
theorem heard_stop_ends_a_demand (lookups typed : Bool) (c : Call) (w : Work) (stop : Stop)
    (heard : (true, stop) ∈ (trace c w).told) (request : ends stop = true) :
    ∃ first, ends first = true ∧
      conclude (.demand typed) (run lookups (.demand typed) c w none).kept
        (run lookups (.demand typed) c w none).answer = .error first := by
  rw [run_follows_trace, notes_decide]
  have found : ((trace c w).told.find? fun t => ends t.2).isSome := by
    rw [List.find?_isSome]; exact ⟨_, heard, by simp [request]⟩
  obtain ⟨first, hfirst⟩ := Option.isSome_iff_exists.mp found
  have holds := List.find?_some hfirst
  exact ⟨first.2, by simp_all, by simp [deciding, hfirst, conclude]⟩

theorem charge_meets_the_end (w : Work) (units : Nat) (before : ∀ s, w.met = some s → ends s) :
    ∀ s, (w.charge units).2.met = some s → ends s := by
  intro s
  unfold Work.charge
  cases h : w.met <;> (repeat' split) <;> simp_all <;> rintro rfl <;> first | assumption | rfl

/-- A nested scope's stop and an unreadable row never end a job: the work
around a scope goes on. -/
theorem local_stops_never_end_a_job (c : Call) : ∀ w : Work,
    (∀ s, w.met = some s → ends s) → ∀ s, (trace c w).work.met = some s → ends s := by
  induction c with
  | says answer => intro w before; simpa [trace] using before
  | charge units next ih =>
    intro w before; exact ih _ _ (charge_meets_the_end w units before)
  | read row next ih => intro w before; exact ih _ _ before
  | within units inner next ihInner ih =>
    intro w before; exact ih _ _ (ihInner (w.enter units) before)
  | asks typed child next ihChild ih =>
    intro w before; exact ih _ _ (ihChild w before)

/-! Vectors replayed by the Rust tests named in the header. -/

/-- A callback that charges, hides what it was told, and answers. -/
def hides (units : Nat) (refuses : Bool) : Call :=
  .charge units fun _ => .says (if refuses then .no 1 else .yes 1)

def bounded : Work := { limit := some 5 }
def cancelled : Work := { fuse := some 0 }

def code : Option Failure → Nat
  | none => 0
  | some (.refused _) => 1
  | some (.stopped _) => 2

/-- A changed-row rule, a scope without lookups and a producer. -/
def callbacks (body : Call) : List Request :=
  [⟨[], [(true, body)]⟩, ⟨[], [(false, body)]⟩, ⟨[body], []⟩]

/-- By callback, then charge within or beyond the limit, then pass or refuse. -/
def callbackVector : List Nat := [0, 1, 2, 2, 0, 1, 2, 2, 0, 1, 2, 2]
def callbackObservations : List Nat :=
  [0, 1, 2].flatMap fun which => [1, 9].flatMap fun units => [false, true].map fun refuses =>
    code (attempt ((callbacks (hides units refuses))[which]?.getD ⟨[], []⟩) bounded).failure

/-- A changed-row rule that hides a failed read: by row readable or not, then
pass or refuse. -/
def faultVector : List Nat := [0, 1, 2, 2]
def faultObservations : List Nat :=
  [[], [7]].flatMap fun torn => [false, true].map fun refuses =>
    let body := .read 7 fun _ => .says (if refuses then .no 1 else .yes 1)
    code (attempt ⟨[], [(true, body)]⟩ { torn }).failure

/-- Three demands: a child that runs `body`, and two around it that each
answer 0 for a refusal. The job passes on what the outermost answers. -/
def quoted (typed : Bool) (body : Call) : Call :=
  let handled : Except Stop Answer → Call
    | .ok answer => .says answer
    | .error _ => .says (.yes 0)
  let passed : Except Stop Answer → Call
    | .ok answer => .says answer
    | .error stop => .says (.failed stop)
  .asks typed (.asks typed (.asks false body handled) handled) passed

/-- A child's body that charges six and passes on a refusal. -/
def charging : Call :=
  .charge 6 fun | none => .says (.yes 3) | some stop => .says (.failed stop)

/-- By demands untyped or typed, then the child's charge fitting, over the
request's budget, cancelled, over a nested scope of its own, or refused and
hidden: how the job ends (0 an answer, 1 a local refusal, 2 the request's
stop) and how many demands it saves. -/
def memoVector : List Nat := [0, 3, 2, 0, 2, 0, 0, 0, 2, 0, 0, 3, 2, 0, 2, 0, 1, 0, 2, 0]
def memoObservations : List Nat :=
  [false, true].flatMap fun typed =>
    [(charging, {}), (charging, bounded), (charging, cancelled),
      (.within 5 charging .says, {}), (hides 6 false, bounded)].flatMap fun (body, w) =>
      let ended := job (quoted typed body) w
      let code := match ended.1 with
        | .ok _ => 0
        | .error stop => if ends stop then 2 else 1
      [code, ended.2.length]

/-- A preview of two outputs: left alone, then cancelled at the second. How
it ends, and how many outputs it keeps. -/
def previewVector : List Nat := [0, 2, 2, 0]
def previewObservations : List Nat :=
  [none, some 1].flatMap fun fuse =>
    let ended := attempt ⟨[hides 1 false, hides 1 false], []⟩ { fuse }
    [code ended.failure, ended.kept.length]

/-- Overrun before observing cancellation, then cancellation at entry. -/
def competingVector : List Nat := [1, 2]
def competingObservations : List Nat :=
  [1, 0].map fun fuse =>
    let body := Call.charge 6 fun _ => hides 6 false
    match (job body { bounded with fuse := some fuse }).1 with
    | .error .budget => 1
    | .error .cancelled => 2
    | _ => 0

theorem competing_vector : competingObservations = competingVector := by decide

theorem callback_vector : callbackObservations = callbackVector := by decide
theorem fault_vector : faultObservations = faultVector := by decide
theorem memo_vector : memoObservations = memoVector := by decide
theorem preview_vector : previewObservations = previewVector := by decide

/-- The hypothesis of `stop_is_absorbing` is met by a rule that hides its
stop, whether it then passes or names a violation. -/
theorem a_hidden_stop_is_reachable :
    ∀ refuses, interruption ⟨[], [(false, hides 9 refuses)]⟩ bounded = some .budget := by
  decide

/-- So is that of `stopped_job_answers_its_stop`, by a child that hides its
stop under enclosing demands. -/
theorem a_hidden_child_stop_is_reachable :
    (trace (quoted false (hides 6 false)) bounded).work.met = some .budget := by
  decide

/-! What may be reported for a selected refusal. Visibility is queried
only after the first hard fault has been ruled out. -/
inductive HardFault where
  | execution
  | storage
  deriving DecidableEq

inductive Report where
  | stopped (fault : HardFault)
  | unavailable
  | decode (author payload : Nat)
  deriving DecidableEq

def report (held observed : Option HardFault) (reader : Nat) (upstream : Option Nat)
    (visible : Nat → Bool) (payload : Nat) : Report :=
  match held.or observed with
  | some fault => .stopped fault
  | none =>
    let author := upstream.getD reader
    if visible author then .decode author payload else .unavailable

theorem a_refusal_is_not_a_stop (reader : Nat) (upstream : Option Nat)
    (visible : Nat → Bool) (payload : Nat) (fault : HardFault) :
    report none none reader upstream visible payload ≠ .stopped fault := by
  simp only [report, Option.or]
  split <;> simp

theorem first_hard_fault_survives (first : HardFault) (later : Option HardFault)
    (reader : Nat) (upstream : Option Nat) (visible : Nat → Bool) (payload : Nat) :
    report (some first) later reader upstream visible payload = .stopped first := by
  rfl

theorem upstream_keeps_its_author (reader author payload : Nat) (visible : Nat → Bool)
    (shown : visible author = true) :
    report none none reader (some author) visible payload = .decode author payload := by
  simp [report, shown]

theorem hidden_refusals_answer_alike (reader a b x y : Nat) (visible : Nat → Bool)
    (ha : visible a = false) (hb : visible b = false) :
    report none none reader (some a) visible x = .unavailable ∧
    report none none reader (some a) visible x = report none none reader (some b) visible y := by
  simp [report, ha, hb]

inductive Evidence where
  | proved | refuted | undecided | notApplicable
  deriving DecidableEq

inductive Check where
  | notApplicable | pass | notRun | stopped | undecided | fail
  deriving DecidableEq

def project : Option Evidence → Check
  | some .proved => .pass
  | some .refuted => .fail
  | some .undecided => .undecided
  | some .notApplicable => .notApplicable
  | none => .notRun

theorem only_proved_can_pass (answer : Option Evidence) :
    project answer = .pass ↔ answer = some .proved := by
  cases answer with
  | none => decide
  | some e => cases e <;> decide

/-- A visible reader (22) propagating hidden or visible authors, a local
refusal, both competing orders of hard fault, and a newly observed stop. -/
def refusalVector : List Nat := [0, 0, 11, 22, 1, 2, 2]
def refusalObservations : List Nat :=
  let run := fun held observed upstream allowed payload =>
    match report held observed 22 upstream (· == allowed) payload with
    | .unavailable => 0
    | .decode author _ => author
    | .stopped .execution => 1
    | .stopped .storage => 2
  [run none none (some 11) 22 5, run none none (some 33) 22 9,
   run none none (some 11) 11 5, run none none none 22 9,
   run (some .execution) (some .storage) (some 11) 11 5,
   run (some .storage) (some .execution) none 22 9, run none (some .storage) none 22 9]

def checkVector : List Nat := [1, 5, 4, 0, 2]
def checkObservations : List Nat :=
  [some Evidence.proved, some .refuted, some .undecided, some .notApplicable, none].map fun v =>
    match project v with
    | .notApplicable => 0
    | .pass => 1
    | .notRun => 2
    | .stopped => 3
    | .undecided => 4
    | .fail => 5

theorem refusal_vector : refusalObservations = refusalVector := by decide
theorem check_vector : checkObservations = checkVector := by decide

def referenceSeal (old proposed : Nat) (candidate : Effects) (bound : Bool) : Nat × List (Nat × Nat) :=
  if candidate.published && bound then (proposed, candidate.stored) else (old, [])

theorem reference_stop (old proposed : Nat) (request : Request) (w : Work) (bound : Bool)
    (halt : (∃ stop, interruption request w = some stop) ∨ bound = false) :
    referenceSeal old proposed (attempt request w) bound = (old, []) := by
  rcases halt with ⟨stop, met⟩ | refused
  · simp [referenceSeal, (stop_is_absorbing request w stop met).2.2.2]
  · simp [referenceSeal, refused]

/-! Work a settlement lends a producer beside its reads, and the bill of a
rehearsal taken up instead of running its callback again. -/

/-- Once the request's work refused a producer a charge, or observed the
request's stop, the producer settles to a stop and lands nothing, whatever it
made of the refusal and however it went on. -/
theorem lent_work_latches (producer : Call) (rules : List (Bool × Call)) (w : Work)
    (heard : Bool) (stop : Stop) (met : (heard, stop) ∈ (trace producer w).told)
    (request : ends stop = true) :
    ∃ first, (settle [producer] w).outputs = [.stopped first] ∧
      (attempt ⟨[producer], rules⟩ w).failure = some (.stopped first) ∧
      (attempt ⟨[producer], rules⟩ w).kept = [] ∧
      (attempt ⟨[producer], rules⟩ w).published = false := by
  have found : ((trace producer w).told.find? fun event => event.2 != .nested).isSome := by
    rw [List.find?_isSome]
    exact ⟨_, met, by cases stop <;> simp_all [ends]⟩
  obtain ⟨first, hfirst⟩ := Option.isSome_iff_exists.mp found
  have interrupted : (trace producer w).interrupted = some first.2 := by
    simp [Trace.interrupted, hfirst]
  have settled : (settling [producer] w).1 = some first.2 := by simp [settling, interrupted]
  have absorbed := stop_is_absorbing ⟨[producer], rules⟩ w first.2 (by
    simp [interruption, settling, interrupted])
  refine ⟨first.2, ?_, absorbed.1,
    stopped_settlement_keeps_nothing ⟨[producer], rules⟩ w first.2 settled, absorbed.2.2.2⟩
  simp [settle, (rule_follows_trace true producer w).1, interrupted]

/-- Takes up what a rehearsal spent, all of it or none. Only a rehearsal that
was refused nothing answers for another request, and only where this work
would have granted the whole of it. -/
def adopt (w : Work) (t : Trace) : Option Work :=
  let total := w.spent + t.work.spent
  if t.refusals.isEmpty && !passes w.scope total && !passes w.limit total then
    some { w with spent := total }
  else none

theorem trace_spends (c : Call) : ∀ w : Work,
    w.spent ≤ (trace c w).work.spent ∧ (w.fuse = none → (trace c w).work.fuse = none) ∧
      (trace c w).work.torn = w.torn := by
  induction c with
  | says answer => intro w; simp [trace]
  | read row next ih => intro w; exact ih _ _
  | charge units next ih =>
    intro w
    have step : w.spent ≤ (w.charge units).2.spent ∧
        (w.fuse = none → (w.charge units).2.fuse = none) ∧ (w.charge units).2.torn = w.torn := by
      unfold Work.charge
      dsimp only
      (repeat' split) <;> simp_all
    have rest := ih (w.charge units).1 (w.charge units).2
    exact ⟨Nat.le_trans step.1 rest.1, fun h => rest.2.1 (step.2.1 h), rest.2.2.trans step.2.2⟩
  | within units inner next ihInner ih =>
    intro w
    have piece := ihInner (w.enter units)
    have rest := ih (trace inner (w.enter units)).answer
      { (trace inner (w.enter units)).work with scope := w.scope }
    exact ⟨Nat.le_trans piece.1 rest.1, fun h => rest.2.1 (piece.2.1 h),
      rest.2.2.trans piece.2.2⟩
  | asks typed child next ihChild ih =>
    intro w
    have inner := ihChild w
    have rest := ih (response typed (trace child w)) (trace child w).work
    exact ⟨Nat.le_trans inner.1 rest.1, fun h => rest.2.1 (inner.2.1 h),
      rest.2.2.trans inner.2.2⟩

theorem trace_scope (c : Call) : ∀ w : Work, (trace c w).work.scope = w.scope := by
  induction c with
  | says answer => intro w; rfl
  | read row next ih => intro w; exact ih _ _
  | charge units next ih =>
    intro w
    have step : (w.charge units).2.scope = w.scope := by
      unfold Work.charge
      dsimp only
      (repeat' split) <;> rfl
    exact (ih _ _).trans step
  | within units inner next _ ih => intro w; exact ih _ _
  | asks typed child next ihChild ih => intro w; exact (ih _ _).trans (ihChild w)

/-- A charge that was granted tells what granted it. -/
theorem granted_charge (w : Work) (units : Nat) (fuse : w.fuse = none)
    (granted : (w.charge units).1 = none) :
    w.charge units = (none, { w with spent := w.spent + units }) ∧
      passes w.scope (w.spent + units) = false := by
  unfold Work.charge at granted ⊢
  simp only [fuse] at granted ⊢
  cases hs : passes w.scope (w.spent + units) <;>
    cases hl : passes w.limit (w.spent + units) <;> simp_all <;>
    (cases w; simp_all)

/-- The same callback refused nothing by `a` runs alike on `b`, which starts
`k` later, if `b` would grant whatever `a` granted. -/
theorem shifted (c : Call) : ∀ (a b : Work) (k : Nat), b.spent = a.spent + k →
    a.fuse = none → b.fuse = none → a.torn = b.torn → (trace c a).refusals = [] →
    (∀ n, n ≤ (trace c a).work.spent → passes a.scope n = false →
      passes b.scope (n + k) = false) →
    (∀ n, n ≤ (trace c a).work.spent → passes b.limit (n + k) = false) →
    trace c b = { trace c a with
      work := { b with spent := (trace c a).work.spent + k } } := by
  induction c with
  | says answer =>
    intro a b k start _ _ _ _ _ _
    simp [trace, ← start]
  | read row next ih =>
    intro a b k start fa fb torn none scope limit
    have same : b.read row = a.read row := by simp [Work.read, torn]
    simp only [trace, List.append_eq_nil_iff] at none scope limit ⊢
    rw [same, ih _ a b k start fa fb torn none.2 scope limit]
  | charge units next ih =>
    intro a b k start fa fb torn none scope limit
    simp only [trace, List.append_eq_nil_iff] at none scope limit ⊢
    have heard : (a.charge units).1 = Option.none := by
      cases h : (a.charge units).1 <;> simp_all
    obtain ⟨sa, ga⟩ := granted_charge a units fa heard
    rw [sa] at none scope limit ⊢
    have within := (trace_spends (next Option.none) { a with spent := a.spent + units }).1
    have gs := scope _ within ga
    have gl := limit _ within
    have sb : b.charge units = (Option.none, { b with spent := a.spent + units + k }) := by
      have total : b.spent + units = a.spent + units + k := by omega
      unfold Work.charge
      simp only [fb, total, gs, gl]
      cases b
      simp_all
    rw [sb, ih _ { a with spent := a.spent + units } { b with spent := a.spent + units + k }
      k rfl fa fb torn none.2 scope limit]
  | within units inner next ihInner ih =>
    intro a b k start fa fb torn none scope limit
    simp only [trace, List.append_eq_nil_iff] at none scope limit ⊢
    have piece := trace_spends inner (a.enter units)
    have rest := (trace_spends (next (trace inner (a.enter units)).answer)
      { (trace inner (a.enter units)).work with scope := a.scope }).1
    have first := ihInner (a.enter units) (b.enter units) k start fa fb torn none.1
      (by
        intro n under grant
        have outer := scope n (Nat.le_trans under rest)
        cases ha : a.scope <;> cases hb : b.scope <;>
          simp_all [Work.enter, passes] <;> omega)
      (fun n under => limit n (Nat.le_trans under rest))
    rw [first]
    have second := ih (trace inner (a.enter units)).answer
      { (trace inner (a.enter units)).work with scope := a.scope }
      { b with spent := (trace inner (a.enter units)).work.spent + k } k rfl
      (piece.2.1 fa) fb (piece.2.2.trans torn) none.2 scope limit
    simp only [Work.enter] at second ⊢
    rw [second]
  | asks typed child next ihChild ih =>
    intro a b k start fa fb torn none scope limit
    simp only [trace, List.append_eq_nil_iff] at none scope limit ⊢
    have inner := trace_spends child a
    have rest := (trace_spends (next (response typed (trace child a))) (trace child a).work).1
    have frame : (trace child a).work.scope = a.scope := trace_scope child a
    have first := ihChild a b k start fa fb torn none.1.1
      (fun n under => scope n (Nat.le_trans under rest))
      (fun n under => limit n (Nat.le_trans under rest))
    have same : response typed (trace child b) = response typed (trace child a) := by
      rw [first]; rfl
    rw [same, first]
    have second := ih (response typed (trace child a)) (trace child a).work
      { b with spent := (trace child a).work.spent + k } k rfl
      (inner.2.1 fa) fb (inner.2.2.trans torn) none.2 (by rw [frame]; exact scope) limit
    rw [second]

/-- A rehearsal taken up leaves what running the callback here would have: its
answer, its spending once, and nothing refused. -/
theorem adopted_equals_serial (c : Call) (rehearsal w later : Work)
    (started : rehearsal.spent = 0) (inputs : rehearsal.torn = w.torn)
    (undisturbed : rehearsal.fuse = none ∧ w.fuse = none)
    (taken : adopt w (trace c rehearsal) = some later) :
    (trace c w).work = later ∧ (trace c w).answer = (trace c rehearsal).answer ∧
      (trace c w).refusals = [] := by
  simp only [adopt] at taken
  split at taken
  · rename_i fits
    have clean : (trace c rehearsal).refusals = [] := by simp_all
    have within : passes w.scope (w.spent + (trace c rehearsal).work.spent) = false := by simp_all
    have limited : passes w.limit (w.spent + (trace c rehearsal).work.spent) = false := by simp_all
    have lower : ∀ (ceiling : Option Nat) (m n : Nat), n ≤ m →
        passes ceiling (w.spent + m) = false → passes ceiling (n + w.spent) = false := by
      intro ceiling m n under grant
      cases ceiling <;> simp_all [passes]
      omega
    have run := shifted c rehearsal w w.spent (by omega) undisturbed.1 undisturbed.2 inputs
      clean (fun n under _ => lower _ _ n under within)
      (fun n under => lower _ _ n under limited)
    rw [run, ← Option.some.inj taken, Nat.add_comm]
    exact ⟨rfl, rfl, clean⟩
  · cases taken

/-- How a producer may handle work it is lent: pass a refusal on, hide it and
answer, hide it and refuse, hide it and spend a little more, handle the stop
of a scope of two units, or pass that stop on as though it were the
commit's. -/
def lent (units : Nat) : List Call :=
  let passed : Option Stop → Call
    | none => .says (.yes 1)
    | some stop => .says (.failed stop)
  [.charge units passed, hides units false, hides units true,
    .charge units fun _ => .charge 1 passed,
    .within 2 (.charge units passed) fun _ => .says (.yes 1),
    .within 2 (.charge units passed) .says]

-- Each row is the way above, what it charges under a limit of five, how the
-- commit ends, and what it spent.
def lentWorkVector : List (List Nat) := [
  [0,2,0,2],
  [0,3,0,3],
  [0,9,2,0],
  [1,2,0,2],
  [1,3,0,3],
  [1,9,2,0],
  [2,2,1,2],
  [2,3,1,3],
  [2,9,2,0],
  [3,2,0,3],
  [3,3,0,4],
  [3,9,2,1],
  [4,2,0,2],
  [4,3,0,0],
  [4,9,0,0],
  [5,2,0,2],
  [5,3,1,0],
  [5,9,1,0]
]
def lentWorkObservations : List (List Nat) :=
  (List.range 6).flatMap fun way => [2, 3, 9].map fun units =>
    let producer := ((lent units)[way]?).getD (.says (.no 0))
    [way, units, code (attempt ⟨[producer], []⟩ bounded).failure,
      (settle [producer] bounded).work.spent]
theorem lent_work_vector : lentWorkObservations = lentWorkVector := by decide

end StoppedAttempt
