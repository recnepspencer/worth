/- Assumptions & Code-Path Map
reviewed_before_head models Tx::decide_key (crates/worth-relational/src/keyed.rs)
and decide_write (crates/worth-relational/src/kernel/idempotency.rs). After authorization
and retention checks, a receipt binds the reviewed request and survives movement.
The head-first mutant loses the acknowledgement. reviewedVector is replayed
through Session::act (with Session::plan_reviewed) in the Rust witnesses below.
Receipt persistence, digest construction and concurrent sealing are outside this model.
System guarantees: quiet_display_preserves_answers, unwoken_commit_leaves_producer,
current_is_complete. A display with an accepted baseline polls after zero or
more drains. Held offers and failed reads never replace that baseline.
Modeled Rust paths: crates/worth-home/src/live/release.rs Home::observes
and crates/worth-home/src/live/posture.rs edge_visible, crates/worth-relational/src/naming/visibility.rs
Record::disclosed_at, crates/worth-query-host/src/live/cursor.rs LiveCursor::poll
and delivered, crates/worth-query-host/src/live/display.rs LiveDisplay::poll, withdrawn and accept.
Assumptions: canonical raw row order and aligned record slots. The hidden
set summarizes placement decisions, including absent owners.
Live group members are expanded, and row fields are readable or absent.
Coverage uses a distinct table. Field masks are handled by LiveFootprint.
Query and producer callbacks are
deterministic functions of those observations and fixed parameters. An event
is one coalesced drain. extra records disclosed movement outside those inputs
(including returning to an earlier commit). Hidden movement may change the
token without changing any observations. A rights identity includes branch,
reader and visible authority. Crossing it ends the accepted interval.
The iff concerns ordinary polls of an accepted display, excluding explicit
renewal and initial/reset offers. The offer collects the earliest future disclosed deadline. The caller
installs only after successful acceptance and asks DisplayQuestion::want for each offer.
crates/worth-query-host/src/memo/answers/display.rs Question::carry uses
dependencies::unmoved in crates/worth-query-host/src/memo/answers/dependencies.rs. A projection models the
declared observations, including empty predicates. Equal projections assume
a complete recorder. The model abstracts the comparison algorithm. Dropping
the comparison changes carryVector even with unchanged rights and subject.
The job projection composes StoppedAttempt with DisplayQuestion's ticket contract.
Unmodeled Rust paths: scheduling between polls, callback honesty, memo storage,
and release races. Window overflow forces Reset and is outside this trace.
The cursor rejects superseded offers before the disclosure/deadline fence.
A later commit remains for the next drain. The publication function models
installation of settled outputs on a fixed base, including its token.
LiveSettled may mutate held state before Demand::poll's
late checked_wake error. The display never invokes Demand or LiveSettled.
Deadline assumptions and mechanical link: collect models ReadView::collect_deadline
(crates/worth-relational/src/view/fields.rs) and deadline_meet
(crates/worth-relational/src/kernel/deadline.rs).
AuthorityExpiry.qnt's unchanged grants and fresh proof bound are summarized by
authority. Home::check_publication_time (crates/worth-home/src/publish.rs) samples
AuthorityClock (crates/worth-home/src/clock.rs) after draft reliance.
Observations::check_fresh (crates/worth-relational/src/commit/observations.rs) checks the bound.
Time is translated to nonnegative offsets. The draft sample summarizes the
open's latest reading. WAL recovery supplies floor. Clock hardware, logging,
and selection criteria are outside this model. The deadline vector exercises
equality, hidden cells, late publication and rollback mutants.
Rust witnesses:
  crates/worth-query-open/tests/suite/reviewed_basis/retries.rs::a_lost_reply_replays_before_the_head_check_and_a_new_key_cannot_rebase
  crates/worth-query-open/tests/suite/valid_until/deadlines.rs::deadline_trace_matches_disclosure_and_both_seal_samples_even_after_recovery
  crates/worth-home/tests/suite/quint_traces/authority_expiry.rs::a_request_lands_only_on_a_right_in_force_when_it_is_published
  crates/worth-query-open/tests/suite/live_frames.rs::supplier_accepts_the_same_frame_across_a_hidden_commit
  crates/worth-query-open/tests/suite/live_frames.rs::row_schedule_follows_the_accepted_pin_across_skips_and_failed_siblings
  crates/worth-query-open/tests/suite/live_frames.rs::edge_only_commit_changes_the_neighbor_producer
  crates/worth-query-open/tests/suite/live_presence_wakes.rs::empty_query_and_coverage_producer_gain_the_first_match
  crates/worth-query-open/tests/suite/typed_splits/confined.rs::live_frames_name_birth_wakes_a_cached_absence
  crates/worth-query-open/tests/suite/display_question.rs::edit_while_screening
-/
import LiveFootprint
import StoppedAttempt
import DisplayQuestion

namespace ShownSnapshot
open LiveFootprint.Delivery

open LiveFootprint (Row Slot page pageReads disclose)

structure Edge where
  source : Nat
  target : Nat
  identity : Option Nat := none
  deriving DecidableEq

structure Holder where
  entities : List Nat
  standing : Bool
  owner : Option Nat := none
  deriving DecidableEq

inductive Name where
  | live (holder : Holder)
  | retired (last : Holder)
  | group (members : List (Bool × Holder))
  deriving DecidableEq

structure Record where
  key : Nat
  state : Name
  deriving DecidableEq

/-- Slots align by raw key, with none on a missing side. Hidden identifiers
denote inaccessible placements (including last placements for retirement).
An edge endpoint absent at this snapshot is inaccessible too. -/
structure Raw where
  hidden : List Nat := []
  rows : List Row := []
  edges : List (Option Edge) := []
  coverage : List (Option Row) := []
  names : List (Option Record) := []
  deriving DecidableEq

def visible (h : List Nat) (id : Nat) := !h.contains id

def edgeVisible (h : List Nat) (e : Edge) :=
  visible h e.source && visible h e.target && e.identity.all (visible h)

def liveHolder (h : List Nat) (x : Holder) :=
  x.standing && x.owner.all (visible h) && x.entities.all (visible h)

def disclosedAt (h : List Nat) (r : Record) :=
  match r.state with
  | .live x => liveHolder h x
  | .retired x => (x.owner.map (fun o => [o]) |>.getD x.entities).all (visible h)
  | .group members => members.any fun m => m.1 && liveHolder h m.2

def readable (h : List Nat) (r : Row) := visible h r.id
def Raw.table (a : Raw) := a.rows.filter (readable a.hidden)
def slots (r : Row) := (r.id, (List.range LiveFootprint.width).map (disclose [] r))

structure Inputs where
  rows : List (Nat × List Slot)
  edges : List Edge
  coverage : List Row
  names : List Record
  deriving DecidableEq

def project {α : Type} (see : α → Bool) (xs : List (Option α)) :=
  xs.filterMap fun x => x.filter see

def inputs (a : Raw) : Inputs :=
  ⟨a.table.map slots, project (edgeVisible a.hidden) a.edges,
    project (readable a.hidden) a.coverage, project (disclosedAt a.hidden) a.names⟩

/-- Inspect both images of a touched key, including a changed placement.
A deletion can be visible only on the before side. -/
def touched {α : Type} [DecidableEq α] (before after : α → Bool)
    (old new : Option α) : Bool :=
  let was := old.any before
  let now := new.any after
  (old != new || was != now) && (was || now)

def observes {α : Type} [DecidableEq α] (before after : α → Bool) :
    List (Option α) → List (Option α) → Bool
  | [], ys => ys.any (touched before after none)
  | x :: xs, [] => touched before after x none || observes before after xs []
  | x :: xs, y :: ys => touched before after x y || observes before after xs ys

theorem untouched {α : Type} [DecidableEq α] (f g : α → Bool) (x y : Option α)
    (silent : touched f g x y = false) : x.filter f = y.filter g := by
  cases x <;> cases y <;> simp [touched, Option.filter] at *
  all_goals grind

theorem unobserved {α : Type} [DecidableEq α] (f g : α → Bool) :
    ∀ xs ys, observes f g xs ys = false → project f xs = project g ys
  | [], [], _ => rfl
  | x :: xs, [], h => by
    simp only [observes, Bool.or_eq_false_iff] at h
    have gone : x.filter f = none := untouched f g x none h.1
    simp only [project, List.filterMap_cons, gone]
    exact unobserved f g xs [] h.2
  | [], y :: ys, h => by
    simp only [observes, List.any_cons, Bool.or_eq_false_iff] at h
    have gone : y.filter g = none := (untouched f g none y h.1).symm
    simp only [project, List.filterMap_cons, gone]
    exact unobserved f g [] ys (by simpa only [observes] using h.2)
  | x :: xs, y :: ys, h => by
    simp only [observes, Bool.or_eq_false_iff] at h
    have rest := unobserved f g xs ys h.2
    unfold project at *
    simp only [List.filterMap_cons, untouched f g x y h.1, rest]

def rowWake (a b : List Row) :=
  a.map Row.id != b.map Row.id || a.map Row.scope != b.map Row.scope ||
    !(LiveFootprint.changes a b).isEmpty

theorem narrow (a b : List Row) (silent : rowWake a b = false) (fp : List Nat) :
    LiveFootprint.wakes fp [] false a b = false := by
  simp [rowWake] at silent
  exact LiveFootprint.unjudged_commit_never_wakes fp [] a b silent.1.1 (by simp [silent.2])

theorem sameSlots : ∀ a b : List Row,
    LiveFootprint.Agree (· ∈ List.range LiveFootprint.width) [] a b →
    a.map slots = b.map slots
  | [], [], _ => rfl
  | x :: xs, y :: ys, ⟨id, fields, tail⟩ => by
    simp only [List.map_cons, sameSlots xs ys tail, List.cons.injEq, and_true]
    exact Prod.ext id (List.map_congr_left fields)
  | [], _ :: _, h => h.elim
  | _ :: _, [], h => h.elim

def wakes (a b : Raw) :=
  rowWake a.table b.table ||
  observes (edgeVisible a.hidden) (edgeVisible b.hidden) a.edges b.edges ||
  observes (readable a.hidden) (readable b.hidden) a.coverage b.coverage ||
  observes (disclosedAt a.hidden) (disclosedAt b.hidden) a.names b.names

theorem unwoken_commit_leaves_producer (a b : Raw)
    (silent : wakes a b = false) :
    inputs a = inputs b ∧ (∀ producer : Inputs → Nat, producer (inputs a) = producer (inputs b)) ∧
    ∀ q, page q [] a.table = page q [] b.table := by
  simp only [wakes, Bool.or_eq_false_iff] at silent
  obtain ⟨⟨⟨rows, edges⟩, coverage⟩, names⟩ := silent
  have same : inputs a = inputs b := by
    have fields := sameSlots _ _ (LiveFootprint.unwoken_agree
      (narrow _ _ rows (List.range LiveFootprint.width)))
    simp only [inputs, fields, unobserved _ _ _ _ edges, unobserved _ _ _ _ coverage,
      unobserved _ _ _ _ names]
  refine ⟨same, fun producer => congrArg producer same, ?_⟩
  exact fun q => LiveFootprint.unwoken_commit_leaves_page q [] _ _ (narrow _ _ rows (pageReads q))

structure State where
  raw : Raw := {}
  rights : Nat := 0
  commit : Nat := 0
  version : Nat := 0
  key : Nat := 0
  deriving DecidableEq

def State.inputs (s : State) := ShownSnapshot.inputs s.raw

structure Event where
  next : State
  extra : Bool := false
  failed : Bool := false

def moved (a : State) (e : Event) : Bool :=
  wakes a.raw e.next.raw || e.extra || decide (a.rights ≠ e.next.rights)

def drain (a : State) (e : Event) : Poll :=
  { drained := { commits := if moved a e then 1 else 0 }
    ending := if e.failed then .failed else .held }

def history : State → List Event → List (Poll × State)
  | _, [] => []
  | a, e :: es => (drain a e, e.next) :: history e.next es

def head : State → List Event → State
  | a, [] => a
  | _, e :: es => head e.next es

/-- Per-transition disclosure predicate, including the intermediate heads of a round trip. -/
def still : State → List Event → Prop
  | _, [] => True
  | a, e :: es => wakes a.raw e.next.raw = false ∧ a.rights = e.next.rights ∧
      e.extra = false ∧ still e.next es

def count (xs : List (Poll × State)) :=
  ((xs.map Prod.fst).map (·.drains (·.commits))).sum

theorem silent_trace (a : State) (es : List Event) :
    count (history a es) = 0 ↔ still a es := by
  induction es generalizing a with
  | nil => simp [count, history, still]
  | cons e es ih =>
    simp only [history, still, count, List.map_cons, List.sum_cons, Nat.add_eq_zero_iff] at *
    rw [ih]
    cases f : e.failed <;> simp [drain, Poll.drains, f, moved, and_assoc, and_left_comm, and_comm]

def answers (a b : State) : Prop :=
  (∀ q, page q [] a.raw.table = page q [] b.raw.table) ∧
  (∀ producer : Inputs → Nat, producer a.inputs = producer b.inputs)

theorem stable_inputs (a : State) (es : List Event) (h : still a es) :
    a.inputs = (head a es).inputs ∧ a.rights = (head a es).rights ∧ answers a (head a es) := by
  induction es generalizing a with
  | nil => simp [head, answers]
  | cons e es ih =>
    obtain ⟨silent, rights, _, rest⟩ := h
    obtain ⟨eq, auth, pages, producers⟩ := ih e.next rest
    obtain ⟨agree, step, pageEq⟩ := unwoken_commit_leaves_producer _ _ silent
    exact ⟨agree.trans eq, rights.trans auth,
      fun q => (pageEq q).trans (pages q),
      fun p => (step p).trans (producers p)⟩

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
  · obtain ⟨_, rights, agree⟩ := stable_inputs a es s
    simp [rights, silent.mpr s, agree, s, due]
  · have pos := Nat.pos_of_ne_zero (mt silent.mp s)
    simp [pos, s]
    split <;> decide

/-- The held offer has survived the cursor drain. Its raw token is for
conditional commands only and need not equal the current head. -/
def accept (pin current : State) (now : Nat) (deadline : Option Nat) : Bool :=
  decide (pin.rights = current.rights) && !expired now deadline

theorem acceptance_fence (pin current : State) (now : Nat) (deadline : Option Nat)
    (installed : accept pin current now deadline = true) :
    pin.rights = current.rights ∧ ∀ t ∈ deadline, now < t := by
  cases deadline <;> simp_all [accept, expired]

theorem withdrawal_first (a : State) (es : List Event) (now : Nat) (deadline : Option Nat)
    (changed : a.rights ≠ (head a es).rights) :
    poll a es now deadline = .withdrawn := by
  simp [poll, (reader_baseline a es).1, changed]

open StoppedAttempt

/-- The publication supplying the pin and the question computed on that pin
must both have finished. The worker reports failures separately from values. -/
structure Run where
  publish : List (Nat × Nat) → State
  request : Request
  work : Work
  program : Nat → Nat → Inputs → Call
  budget : Work
  reply : DisplayQuestion.Claim State
  atInstall : State
  installed : Nat

/-- The abstract key carries the state it uniquely identifies. -/
def Run.body (r : Run) :=
  r.program r.reply.question r.reply.view.rights r.reply.view.inputs

def completed (r : Run) : Option Nat :=
  let result := attempt r.request r.work
  if result.published ∧ r.publish result.stored = r.reply.view then
    match (job r.body r.budget).1 with
    | .ok (.yes v) => some v
    | _ => none
  else none

def current (a : State) (es : List Event) (now : Nat) (deadline : Option Nat)
    (question launch : Nat) (r : Run) :=
  if accept a r.atInstall r.installed deadline = true ∧ poll a es now deadline = .quiet then
    DisplayQuestion.standing ⟨a, question, launch⟩ r.reply (completed r)
  else none

theorem current_is_complete (a : State) (es : List Event) (now : Nat)
    (deadline : Option Nat) (question launch v : Nat) (r : Run)
    (shown : current a es now deadline question launch r = some v) :
    (attempt r.request r.work).published = true ∧ r.publish (attempt r.request r.work).stored = a ∧
    interruption r.request r.work = none ∧ firstRequest r.budget (trace r.body r.budget).charges = none ∧
    (job r.body r.budget).1 = .ok (.yes v) ∧ r.reply = ⟨a, question, launch⟩ ∧
    (job (r.program question (head a es).rights (head a es).inputs) r.budget).1 = .ok (.yes v) ∧
    a.rights = r.atInstall.rights ∧
    (prior a es).last = a ∧ a.rights = (head a es).rights ∧
    a.inputs = (head a es).inputs ∧ answers a (head a es) ∧ ∀ t ∈ deadline, now < t := by
  unfold current at shown
  split at shown
  next admitted =>
    obtain ⟨installed, quiet⟩ := admitted
    obtain ⟨auth, _⟩ := acceptance_fence _ _ _ _ installed
    obtain ⟨key, done⟩ := DisplayQuestion.current_key _ _ _ _ shown
    obtain ⟨same, path, live⟩ := (quiet_display_preserves_answers a es now deadline).mp quiet
    obtain ⟨inputs, rights, _⟩ := stable_inputs a es path
    unfold completed at done
    dsimp only at done
    split at done
    case isFalse => contradiction
    next landed =>
      have answer : (job r.body r.budget).1 = .ok (.yes v) := by
        split at done <;> simp_all
      refine ⟨landed.1, landed.2.trans (congrArg DisplayQuestion.Claim.view key), ?_, ?_, answer,
        key, ?_, auth, (reader_baseline a es).1, rights, inputs, same, live⟩
      · cases met : interruption r.request r.work with
        | none => simp
        | some stop =>
          have denied := (stop_is_absorbing _ _ _ met).2.2.2
          simp [denied] at landed
      · cases met : firstRequest r.budget (trace r.body r.budget).charges with
        | none => simp
        | some stop => simp [stopped_job_answers_its_stop _ _ _ met] at answer
      · simpa only [Run.body, key, rights, inputs] using answer
  next => contradiction

def replay (a b : Raw) (read : Inputs → Nat) :=
  let base : State := {raw := a}
  let event : Event := {next := {raw := b, commit := 1, version := 1}}
  if poll base [event] 0 none = .offered then read (inputs b) else read (inputs a)

def row (id x : Nat) : Row := ⟨id, [some x], 0⟩
def field (i : Inputs) (id : Nat) :=
  match (i.rows.lookup id).bind List.head? with
  | some (.value n) => n.toNat
  | _ => 0

def parts (x : Nat) : Raw := {hidden := [8], rows := [row 8 99, row 1 x]}
def solids : Raw := {hidden := [8], rows := [row 1 1, row 2 23]}
def linked : Raw := {solids with edges := [some ⟨1,2,none⟩]}
def neighbor (i : Inputs) :=
  match i.edges.find? (·.source == 1) with
  | some e => field i e.target
  | none => 0
def covered (i : Inputs) :=
  ((i.coverage.head?.bind (·.stored 0)).getD 0).toNat
def lots : Raw := {hidden := [8], rows := [row 3 9]}
def namedLot : Raw := {lots with names := [some ⟨7, .live ⟨[3],true,none⟩⟩]}
def resolve (i : Inputs) :=
  match i.names.find? (·.key == 7) with
  | some ⟨_, .live ⟨[id],_,_⟩⟩ => field i id
  | _ => 0

def rowsVector : List Nat := [17,41]
def edgesVector : List Nat := [0,23,0]
def coverageVector : List Nat := [0,37]
def namesVector : List Nat := [0,9]

theorem rows_conform :
    [field (inputs (parts 17)) 1, replay (parts 17) (parts 41) (field · 1)] = rowsVector := by decide
theorem edges_conform :
    [neighbor (inputs solids), replay solids linked neighbor, replay linked solids neighbor] = edgesVector := by decide
theorem coverage_conform :
    [covered (inputs {}), replay {} {hidden := [8], coverage := [some (row 8 99), some (row 4 37)]} covered] = coverageVector := by decide
theorem names_conform :
    [resolve (inputs lots), replay lots namedLot resolve] = namesVector := by decide

def privateEdit : Raw :=
  {hidden := [8], rows := [row 8 99], coverage := [some (row 8 99)],
   edges := [some ⟨1,2,some 8⟩], names := [some ⟨7,.live ⟨[8],true,none⟩⟩]}

theorem hidden_offer_witness :
    poll {} [⟨{raw := privateEdit, commit := 1},false,false⟩] 0 none = .quiet ∧
    accept {} {raw := privateEdit, commit := 1} 0 none = true ∧
    inputs privateEdit = inputs {} := by decide

theorem disclosure_witness :
    wakes solids {solids with edges := [some ⟨1,2,some 8⟩]} = false ∧
    wakes solids {solids with edges := [some ⟨1,8,none⟩]} = false ∧
    wakes solids {solids with edges := [some ⟨8,2,none⟩]} = false ∧
    wakes lots {lots with names := [some ⟨7,.retired ⟨[3],false,none⟩⟩]} = true ∧
    wakes lots {lots with names := [some ⟨7,.group [(false,⟨[3],true,none⟩),(true,⟨[8],true,none⟩)]⟩]} = false ∧
    wakes lots {lots with names := [some ⟨7,.group [(true,⟨[3],true,none⟩)]⟩]} = true := by decide


/-- Each view has a unique offer key. Only the declared projection matters
when transferring a launch, including its subject and disclosure scope. -/
def transfer (observe : Inputs → Nat → List Nat) (old next : State)
    (subject requested launch : Nat) (timely : Bool) : DisplayQuestion.Claim State :=
  if subject = requested ∧ old.rights = next.rights ∧ timely ∧
      observe old.inputs subject = observe next.inputs requested then
    ⟨next, requested, launch⟩
  else ⟨next, requested, launch + 1⟩

theorem carried_question_is_unchanged (observe : Inputs → Nat → List Nat)
    (old next : State) (s q k : Nat) (timely : Bool)
    (kept : (transfer observe old next s q k timely).launch = k) :
    s = q ∧ old.rights = next.rights ∧ timely ∧
    observe old.inputs s = observe next.inputs q := by
  unfold transfer at kept
  split at kept
  · assumption
  · simp at kept

theorem shown_answer_belongs_to_shown_view (observe : Inputs → Nat → List Nat)
    (old next : State) (s q k v : Nat) (timely : Bool) (work : List Nat → Nat)
    (served : DisplayQuestion.standing (transfer observe old next s q k timely)
      ⟨next, q, k⟩ (some (work (observe old.inputs s))) = some v) :
    s = q ∧ old.rights = next.rights ∧ timely ∧ work (observe next.inputs q) = v := by
  obtain ⟨key, value⟩ := DisplayQuestion.current_key _ _ _ _ served
  have kept := congrArg DisplayQuestion.Claim.launch key.symm
  obtain ⟨subject, scope, valid, inputsEq⟩ :=
    carried_question_is_unchanged observe old next s q k timely kept
  exact ⟨subject, scope, valid, by rw [← inputsEq]; exact Option.some.inj value⟩

def carryVector : List Nat := [1,1,2]
def carryTrace : List Nat :=
  let observe := fun i q => [field i q]
  let a : State := {raw := parts 1}
  let b : State := {raw := {rows := [row 1 1, row 2 5]}, key := 1}
  let c : State := {raw := parts 7, key := 2}
  let first := transfer observe a b 1 1 1 true
  [1, first.launch, (transfer observe b c 1 1 first.launch true).launch]

theorem carry_conforms : carryTrace = carryVector := by decide

def jobVector : List Nat := [0,7]
/-- The replay installs one settled value and reads it back from the claimed row. -/
def publishRow (key : Nat) (stored : List (Nat × Nat)) : State :=
  {key, raw := {rows := stored.map fun pair => row 4 pair.2}}

def runFor (key value : Nat) : Run :=
  let pin := publishRow key [(0,value)]
  ⟨publishRow key, ⟨[.says (.yes value)],[]⟩, {}, fun q _ i => .says (.yes (field i q)),
   {}, ⟨pin,4,key⟩, pin, 1⟩

def successful := runFor 2 7
def jobTrace :=
  [runFor 1 1, successful].map fun run =>
    (current successful.reply.view [] 2 (some 3) 4 2 run).getD 0

theorem job_conforms : jobTrace = jobVector := by decide

theorem publication_witness :
    completed {successful with atInstall := {successful.atInstall with commit := 9}} = some 7 ∧
    completed {successful with request := ⟨[.says (.yes 6)],[]⟩} = none ∧
    completed {successful with reply := {successful.reply with
      view := {successful.reply.view with version := 1}}} = none ∧
    completed {successful with budget := {met := some .cancelled}} = none ∧
    completed {successful with work := {limit := some 0}, request := ⟨[.charge 1 (fun _ => .says (.yes 7))],[]⟩} = none := by decide

theorem failed_then_skipped :
    let old : State := {commit := 1}
    let path : List Event := [⟨{commit := 2},true,true⟩,⟨{commit := 1, version := 2},true,false⟩]
    (prior old path).last.commit = 1 ∧ poll old path 0 none = .offered ∧
    poll old [] 5 (some 5) = .offered ∧
    poll old [⟨{rights := 1},false,false⟩] 0 none = .withdrawn ∧
    accept old {commit := 2, version := 2} 0 none = true ∧
    accept old {rights := 1} 0 none = false ∧ accept old old 1 (some 1) = false ∧
    accept old old 0 (some 1) = true := by decide

theorem skipped_offer_restarts_from_accepted (a : State) (es : List Event) :
    (prior a es).last = a := (reader_baseline a es).1

theorem skipped_witness :
    (prior {} [⟨{commit := 9}, true, false⟩]).last.commit = 0 ∧
    poll {} [⟨{version := 2}, true, false⟩] 0 none = .offered ∧
    poll {} [⟨{commit := 2}, false, false⟩] 0 none = .quiet := by decide

/-- Offsets from the first display sample. Visibility includes both the
row and field verdict. A reduction contributes only its selected readout. -/
def collect (now : Nat) : List (Bool × Nat) → Option Nat
  | [] => none
  | (shown, t) :: rest =>
    let later := collect now rest
    if shown && decide (now < t) then some (min t (later.getD t)) else later

theorem hidden_deadline_is_quiet (now t : Nat) (xs : List (Bool × Nat)) :
    collect now ((false, t) :: xs) = collect now xs := by
  simp [collect]

theorem wake_is_after_now (now : Nat) (xs : List (Bool × Nat)) :
    ∀ t ∈ collect now xs, now < t := by
  induction xs with
  | nil => simp [collect]
  | cons x xs ih =>
    rcases x with ⟨shown, t⟩
    rw [collect]
    by_cases h : shown && decide (now < t)
    · have ht : now < t := by simpa using (Bool.and_eq_true_iff.mp h).2
      simp only [h, ↓reduceIte]
      cases e : collect now xs with
      | none => simp [ht]
      | some b =>
        have hb := ih b (by simp [e])
        simp <;> omega
    · simpa [h] using ih

theorem deadlineMin (now bound : Nat) (xs : List (Bool × Nat)) :
    (collect now xs).any (· ≤ bound) = true ↔
    ∃ t, (true, t) ∈ xs ∧ now < t ∧ t ≤ bound := by
  induction xs with
  | nil => simp [collect]
  | cons x xs ih =>
    rcases x with ⟨shown, t⟩
    have step : (∃ u, (true, u) ∈ (shown, t) :: xs ∧ now < u ∧ u ≤ bound) ↔
        (shown = true ∧ now < t ∧ t ≤ bound) ∨ (collect now xs).any (· ≤ bound) = true := by
      rw [ih]
      simp only [List.mem_cons, Prod.mk.injEq, or_and_right, exists_or]
      grind
    rw [step, collect]
    cases shown <;> cases collect now xs <;> by_cases h : now < t <;>
      simp [h] <;> omega

/-- AuthorityExpiry.lands supplies the exclusive authority boundary.
The same writer sample must also clear the draft's relied deadline. -/
def lands (draft wall floor authority deadline : Nat) : Bool :=
  decide (draft < deadline ∧ floor ≤ wall ∧ max draft wall < authority ∧
    max draft wall < deadline)

theorem clockFloor (draft wall floor authority deadline : Nat) (rolledBack : wall < floor) :
    lands draft wall floor authority deadline = false := by
  simp [lands, Nat.not_le.mpr rolledBack]

theorem relied_deadline_binds_the_seal (draft wall floor authority deadline : Nat)
    (ok : lands draft wall floor authority deadline = true) :
    floor ≤ wall ∧ max draft wall < min authority deadline := by
  simp [lands] at ok
  omega

def deadlineVector : List Nat := [2, 0, 0, 1, 0, 0, 0, 0]

def deadlineTrace : List Nat :=
  [(collect 0 [(true, 4), (true, 2)]).getD 0,
   (collect 2 [(true, 2)]).getD 0, (collect 0 [(false, 1)]).getD 0,
   (lands 1 1 0 9 2).toNat, (lands 2 2 0 9 2).toNat, (lands 3 3 0 9 2).toNat,
   (lands 1 2 0 9 2).toNat, (lands 1 0 1 9 2).toNat]

theorem deadlines_conform : deadlineTrace = deadlineVector := by decide

inductive ReviewedResult where
  | executed | replayed | conflict | moved
  deriving DecidableEq

def reviewedWrite (receipt : Option Nat) (request reviewed live : Nat) : ReviewedResult :=
  match receipt with
  | some saved => if saved = request then .replayed else .conflict
  | none => if reviewed = live then .executed else .moved

theorem reviewed_before_head (saved request reviewed live : Nat) :
    reviewedWrite (some saved) request reviewed live =
      (if saved = request then .replayed else .conflict) ∧
    (reviewedWrite none request reviewed live = .executed ↔ reviewed = live) := by
  simp [reviewedWrite]

def reviewedVector : List Nat := [0, 1, 2, 3]

-- Commit at 0, lose the reply, retry after moving to 1, then change
-- the payload and finally use a new key against the same stale review.
def reviewedTrace : List Nat :=
  [reviewedWrite none 7 0 0, reviewedWrite (some 7) 7 0 1,
   reviewedWrite (some 7) 8 0 1, reviewedWrite none 7 0 1].map fun
    | .executed => 0 | .replayed => 1 | .conflict => 2 | .moved => 3

theorem reviewed_conforms : reviewedTrace = reviewedVector := by decide

end ShownSnapshot
