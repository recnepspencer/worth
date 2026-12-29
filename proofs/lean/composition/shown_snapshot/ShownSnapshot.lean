/- Assumptions & Code-Path Map
System guarantees: quiet_display_preserves_answers, unwoken_commit_leaves_producer,
current_is_complete. A display with an accepted baseline polls after zero or
more drains. Held offers and failed reads never replace that baseline.
Modeled Rust paths: crates/worth-home/src/live/release.rs Home::observes
and crates/worth-home/src/live/posture.rs edge_visible, crates/worth-relational/src/naming/visibility.rs
Record::disclosed_at, crates/worth-query-host/src/live/cursor.rs LiveCursor::poll
and delivered, crates/worth-query-host/src/live/display.rs LiveDisplay::poll, withdrawn and accept.
Assumptions: inputs are canonical disclosed observations, including empty
coverage, missing names and absent fields. Query and producer callbacks are
deterministic functions of those observations and fixed parameters. An event
is one coalesced drain. extra records disclosed movement outside those inputs
(including returning to an earlier commit). Hidden movement may change the
token without changing any observations. A rights identity includes branch,
reader and visible authority. Crossing it ends the accepted interval.
The iff concerns ordinary polls of an accepted display, excluding explicit
renewal and initial/reset offers. The caller supplies the minimum deadline,
installs only after successful acceptance and keys jobs by the exact view.
The job projection composes StoppedAttempt with LatestJob's ticket contract.
Unmodeled Rust paths: scheduling between polls, callback honesty, memo storage,
and release races. LiveSettled may mutate held state before Demand::poll's
late checked_wake error. The display never invokes Demand or LiveSettled.
Rust witnesses:
  crates/worth-query-host/tests/suite/live_frames.rs::row_schedule_follows_the_accepted_pin_across_skips_and_failed_siblings
  crates/worth-query-host/tests/suite/live_frames.rs::edge_only_commit_changes_the_neighbor_producer
  crates/worth-query-host/tests/suite/live_presence_wakes.rs::empty_query_and_coverage_producer_gain_the_first_match
  crates/worth-query-host/tests/suite/typed_splits/confined.rs::live_frames_name_birth_wakes_a_cached_absence
  crates/worth-query-host/tests/suite/live_frames.rs::current_job_replays_the_display_trace
-/
import LiveFootprint
import StoppedAttempt
import LatestJob

namespace ShownSnapshot
open LiveFootprint.Delivery

@[ext] structure Inputs where
  rows : List LiveFootprint.Row := []
  edges : List Nat := []
  coverage : List Nat := []
  names : List Nat := []
  deriving DecidableEq

def wakes (a b : Inputs) : Bool :=
  decide (a.rows ≠ b.rows) || decide (a.edges ≠ b.edges) ||
  decide (a.coverage ≠ b.coverage) || decide (a.names ≠ b.names)

theorem unwoken_commit_leaves_producer (a b : Inputs) (producer : Inputs → Nat)
    (silent : wakes a b = false) : producer a = producer b := by
  cases a
  cases b
  simp [wakes] at silent
  obtain ⟨⟨⟨h,i⟩,j⟩,k⟩ := silent
  simp [h,i,j,k]

structure State where
  inputs : Inputs := {}
  rights : Nat := 0
  commit : Nat := 0
  version : Nat := 0
  key : Nat := 0
  deriving DecidableEq

structure Event where
  next : State
  extra : Bool := false
  failed : Bool := false

def moved (a : State) (e : Event) : Bool :=
  wakes a.inputs e.next.inputs || e.extra || decide (a.rights ≠ e.next.rights)

def drain (a : State) (e : Event) : Poll :=
  { drained := { commits := if moved a e then 1 else 0 }
    ending := if e.failed then .failed else .held }

def history : State → List Event → List (Poll × State)
  | _, [] => []
  | a, e :: es => (drain a e, e.next) :: history e.next es

def head : State → List Event → State
  | a, [] => a
  | _, e :: es => head e.next es

/-- Independent trace predicate, including the intermediate heads of a round trip. -/
def still : State → List Event → Prop
  | _, [] => True
  | a, e :: es => a.inputs = e.next.inputs ∧ a.rights = e.next.rights ∧
      e.extra = false ∧ still e.next es

def count (xs : List (Poll × State)) :=
  ((xs.map Prod.fst).map (·.drains (·.commits))).sum

theorem silent_trace (a : State) (es : List Event) :
    count (history a es) = 0 ↔ still a es := by
  induction es generalizing a with
  | nil => simp [count, history, still]
  | cons e es ih =>
    have eq : wakes a.inputs e.next.inputs = false ↔ a.inputs = e.next.inputs := by
      cases a
      cases e with
      | mk next extra failed =>
        cases next
        simp [wakes, Inputs.ext_iff, and_assoc]
    simp only [history, still, count, List.map_cons, List.sum_cons, Nat.add_eq_zero_iff] at *
    rw [ih]
    cases f : e.failed <;> simp [drain, Poll.drains, f, moved, eq, and_assoc, and_left_comm, and_comm]

theorem stable_inputs (a : State) (es : List Event) (h : still a es) :
    a.inputs = (head a es).inputs ∧ a.rights = (head a es).rights := by
  induction es generalizing a with
  | nil => simp [head]
  | cons e es ih =>
    obtain ⟨same, rights, _, rest⟩ := h
    exact ⟨same.trans (ih e.next rest).1, rights.trans (ih e.next rest).2⟩

def start (a : State) : Reader State := ⟨a, {}⟩
def finish : Poll := { ending := .told }

def prior (a : State) (es : List Event) := (start a).run (history a es)
def debt (a : State) (es : List Event) :=
  ((prior a es).cursor.report {}).2.owed.commits

theorem reader_baseline (a : State) (es : List Event) :
    (prior a es).last = a ∧ debt a es = count (history a es) := by
  have waiting : ∀ x ∈ history a es, x.1.ending ≠ .told := by
    induction es generalizing a with
    | nil => simp [history]
    | cons e es ih =>
      simp only [history, List.mem_cons]
      rintro x (h | h)
      · subst x
        simp [drain]
        split <;> decide
      · exact ih e.next x h
  have atomic := delivery_is_atomic State (start a) (history a es) finish
    (head a es) waiting (by decide)
  have held : ∀ p ∈ (history a es).map Prod.fst, p.ending ≠ .told := by
    intro p hp
    obtain ⟨x,hx,h⟩ := List.mem_map.mp hp
    exact h ▸ waiting x hx
  obtain ⟨w, report, commits, _⟩ := failed_poll_keeps_debt (start a).cursor
    ((history a es).map Prod.fst) finish held (by decide)
  refine ⟨atomic.1, ?_⟩
  unfold debt prior
  rw [atomic.2.1]
  simp only [finish, Cursor.poll, Cursor.follow, Option.some.injEq] at report
  rw [report]
  simpa [count, finish, start, Cursor.holds, Poll.drains] using commits

inductive Frame where
  | quiet | offered | withdrawn | reset
  deriving DecidableEq

def expired (now : Nat) (deadline : Option Nat) := deadline.any (· ≤ now)

def poll (a : State) (es : List Event) (now : Nat) (deadline : Option Nat) : Frame :=
  let base := (prior a es).last
  let current := head a es
  if base.rights ≠ current.rights then .withdrawn
  else if debt a es > 0 || expired now deadline then .offered else .quiet

def answers (a b : State) : Prop :=
  (∀ q, LiveFootprint.page q [] a.inputs.rows = LiveFootprint.page q [] b.inputs.rows) ∧
  (∀ producer : Inputs → Nat, producer a.inputs = producer b.inputs)

theorem quiet_display_preserves_answers (a : State) (es : List Event)
    (now : Nat) (deadline : Option Nat) :
    poll a es now deadline = .quiet ↔ answers a (head a es) ∧ still a es ∧
      (∀ t ∈ deadline, now < t) := by
  obtain ⟨base, owed⟩ := reader_baseline a es
  have due : expired now deadline = false ↔ ∀ t ∈ deadline, now < t := by
    cases deadline <;> simp [expired]
  have silent := silent_trace a es
  simp only [poll, base, owed]
  by_cases s : still a es
  · obtain ⟨inputs, rights⟩ := stable_inputs a es s
    have agree : answers a (head a es) := by
      refine ⟨fun q => ?_, fun p => unwoken_commit_leaves_producer _ _ p ?_⟩
      · rw [inputs]
      · simp [inputs, wakes]
    simp [rights, silent.mpr s, agree, s, due]
  · have pos := Nat.pos_of_ne_zero (mt silent.mp s)
    simp [pos, s]
    split <;> decide

/-- A candidate read on a pin. A second sampling of the head here would
authorize stale answers if a writer landed between the samples. -/
def token (s : State) := (s.commit, s.version)

def accept (pin current : State) (now : Nat) (deadline : Option Nat) : Bool :=
  let expected := token pin
  decide (pin.rights = current.rights ∧ expected = token current) && !expired now deadline

theorem acceptance_fence (pin current : State) (now : Nat) (deadline : Option Nat)
    (installed : accept pin current now deadline = true) :
    pin.rights = current.rights ∧ pin.commit = current.commit ∧
      pin.version = current.version ∧ ∀ t ∈ deadline, now < t := by
  cases deadline <;> simp [accept, expired, token] at * <;> simp_all [and_assoc]

theorem withdrawal_first (a : State) (es : List Event) (now : Nat) (deadline : Option Nat)
    (changed : a.rights ≠ (head a es).rights) :
    poll a es now deadline = .withdrawn := by
  simp [poll, (reader_baseline a es).1, changed]

open StoppedAttempt

/-- The publication supplying the pin and the question computed on that pin
must both have finished. The worker reports failures separately from values. -/
structure Run where
  request : Request
  work : Work
  program : Nat → Nat → Inputs → Call
  budget : Work
  reply : LatestJob.Claim State
  atInstall : State
  installed : Nat

/-- The abstract key carries the state it uniquely identifies. -/
def Run.body (r : Run) :=
  r.program r.reply.question r.reply.view.rights r.reply.view.inputs

def completed (r : Run) : Option Nat :=
  if (attempt r.request r.work).published then
    match (job r.body r.budget).1 with
    | .ok (.yes v) => some v
    | _ => none
  else none

def current (a : State) (es : List Event) (now : Nat) (deadline : Option Nat)
    (question launch : Nat) (r : Run) :=
  if accept a r.atInstall r.installed deadline = true ∧ poll a es now deadline = .quiet then
    LatestJob.standing ⟨a, question, launch⟩ r.reply (completed r)
  else none

theorem current_is_complete (a : State) (es : List Event) (now : Nat)
    (deadline : Option Nat) (question launch v : Nat) (r : Run)
    (shown : current a es now deadline question launch r = some v) :
    interruption r.request r.work = none ∧ (trace r.body r.budget).work.met = none ∧
    (job r.body r.budget).1 = .ok (.yes v) ∧ r.reply = ⟨a, question, launch⟩ ∧
    (job (r.program question (head a es).rights (head a es).inputs) r.budget).1 = .ok (.yes v) ∧
    token a = token r.atInstall ∧ a.rights = r.atInstall.rights ∧
    (prior a es).last = a ∧ a.rights = (head a es).rights ∧
    a.inputs = (head a es).inputs ∧ answers a (head a es) ∧ ∀ t ∈ deadline, now < t := by
  unfold current at shown
  split at shown
  next admitted =>
    obtain ⟨installed, quiet⟩ := admitted
    obtain ⟨auth, commit, generation, _⟩ := acceptance_fence _ _ _ _ installed
    obtain ⟨key, done⟩ := LatestJob.current_key _ _ _ _ shown
    obtain ⟨same, path, live⟩ := (quiet_display_preserves_answers a es now deadline).mp quiet
    obtain ⟨inputs, rights⟩ := stable_inputs a es path
    have answer : (job r.body r.budget).1 = .ok (.yes v) := by
      unfold completed at done
      split at done
      · split at done <;> simp_all
      · contradiction
    refine ⟨?_, ?_, answer, key, ?_, ?_, auth, (reader_baseline a es).1, rights, inputs, same, live⟩
    · cases met : interruption r.request r.work with
      | none => simp
      | some stop =>
        have denied := (stop_is_absorbing _ _ _ met).2.2.2
        simp [completed, denied] at done
    · cases met : (trace r.body r.budget).work.met with
      | none => simp
      | some stop => simp [completed, stopped_job_answers_its_stop _ _ _ met] at done
    · simpa only [Run.body, key, rights, inputs] using answer
    · simp [token, commit, generation]
  next => contradiction

/-- Rust reads the old answer and the answer after one isolated change. -/
def replay (input : Inputs) (read : Inputs → Nat) :=
  let base : State := {}
  let event : Event := { next := {inputs := input, commit := 1, version := 1} }
  [read base.inputs, if poll base [event] 0 none = .offered then read input else read base.inputs]

def rowsVector : List Nat := [0,1]
def edgesVector : List Nat := [0,1]
def coverageVector : List Nat := [0,1]
def namesVector : List Nat := [0,1]

theorem rows_conform :
    replay {rows := [⟨1,[some 1],0⟩]} (fun i => ((i.rows.head?.bind (·.stored 0)).getD 0).toNat) = rowsVector := by decide
theorem edges_conform : replay {edges := [2]} (·.edges.length) = edgesVector := by decide
theorem coverage_conform : replay {coverage := [1]} (·.coverage.length) = coverageVector := by decide
theorem names_conform : replay {names := [3]} (·.names.length) = namesVector := by decide

def jobVector : List Nat := [0,7]
def successful : Run := ⟨⟨[],[]⟩, {}, fun q _ _ => .says (.yes (q+3)), {}, ⟨{key := 2},4,2⟩, {key := 2}, 1⟩
def jobTrace :=
  [({successful with reply := ⟨{key := 1},4,1⟩} : Run), successful].map fun run =>
    (current {key := 2} [] 2 (some 3) 4 2 run).getD 0

theorem job_conforms : jobTrace = jobVector := by decide

theorem failed_then_skipped :
    let old : State := {commit := 1}
    let path : List Event := [⟨{commit := 2},true,true⟩,⟨{commit := 1, version := 2},true,false⟩]
    (prior old path).last.commit = 1 ∧ poll old path 0 none = .offered ∧
    poll old [] 5 (some 5) = .offered ∧
    poll old [⟨{rights := 1},false,false⟩] 0 none = .withdrawn ∧
    accept old {commit := 1, version := 2} 0 none = false ∧
    accept old old 0 (some 1) = true := by decide

theorem skipped_offer_restarts_from_accepted (a : State) (es : List Event) :
    (prior a es).last = a := (reader_baseline a es).1

theorem skipped_witness :
    (prior {} [⟨{commit := 9}, true, false⟩]).last.commit = 0 ∧
    poll {} [⟨{version := 2}, true, false⟩] 0 none = .offered ∧
    poll {} [⟨{commit := 2}, false, false⟩] 0 none = .quiet := by decide

end ShownSnapshot
