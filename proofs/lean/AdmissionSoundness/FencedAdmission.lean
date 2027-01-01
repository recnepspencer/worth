/-
Why a job's result lands only through the lease of its live attempt, at
the home's present recovery epoch: a zombie worker's lease, an attempt a
probe fenced and a lease issued before a crash all land nothing.

Conformance: `fencedVector` is how an admission answers the lease of the
live attempt, of the attempt it superseded, of the live attempt after a
crash and reopen, and of the live attempt once expired: 1 landed, 2 lease
refused, 3 lease expired, 4 stale attempt, checked in that order. The
worth-jobs suite (`crates/worth-jobs/tests/suite/formal_vectors.rs`)
parses the list from this file and drives the same four admissions
through a live job host, and `fenced_vector` proves the model produces
it.
-/

/- Assumptions & Code-Path Map
The additional guarantees admitted_answer_holds and landed_intake_answer_holds
compose the transport predicate with all observations since the asking write.
Each observation is one commit since the ask and says it crossed nothing the
question read, under both audiences: Draft::open_question and
effect_fence (crates/worth-query-host/src/write/answer/evidence.rs) walk the
answer line for it (crates/worth-relational/src/readings/answer_line.rs), and
undo takes the newest off that line. EffectFence::check
(crates/worth-relational/src/readings/effect_line.rs) supplies the candidate and
authority at publication, by ReadView::holds_onward. JobHost::complete and opened
(crates/worth-jobs/src/admit.rs) require live transport. attach_job_land
(crates/worth-jobs/src/intake_records.rs) consumes the waiting disposition instead.
The mutants drop history, keep an undone edit, use intake instead of candidate,
omit authority or demand expired transport. answer_vector witnesses the
successful paths, an ABA, an undone edit and the rejected merges, replayed in
crates/worth-jobs/tests/suite/formal_vectors.rs.
This abstracts storage, grant evaluation, hash collisions and clock issuance.
System guarantee: an admission that lands names this home at its present
recovery epoch and the job's latest, unfenced, unexpired attempt
(`fenced_admission_matches_active_generation`); a superseded attempt never
lands (`a_superseded_attempt_never_lands`), nor one a probe fenced
(`a_fenced_attempt_never_lands`).

Assumptions:
  A1 A lease is admitted only once its signature verifies and it names
     this home at its present recovery epoch: `JobLeaseToken::verify`
     (crates/worth-jobs/src/lease.rs). Mutant: the `recovery_epoch` check
     omitted.
  A2 The admission commit requires the lease unexpired and its attempt
     live, unfenced and the job's latest: `opened` in
     crates/worth-jobs/src/admit.rs and `JobRun::require_live`
     (crates/worth-jobs/src/record.rs). Mutant: the `generation` check
     omitted.
  A3 Each issued attempt takes the next generation, and a probe of an
     expired one fences it before the ledger sends again: `JobRun::issue`
     and `JobRun::probe` (crates/worth-jobs/src/record.rs).
  Renewal: JobHost::heartbeat and worker_change (crates/worth-jobs/src/control.rs),
  JobRun::renew (crates/worth-jobs/src/record/control.rs) replace the deadline only for a
  current attempt and clamp it to the configured ceiling. Cancellation
  removes running standing. Mutants allow stale renewal and ignore the
  ceiling. renewal_bounds and renewal_vector check the bound and the
  reachable replacement, cancellation and expiry cases. Progress and
  blob custody are outside this time model.
  For a dispatch deadline, admitted_before_deadline inducts over arbitrary
  issue, renewal and probe events. JobRun::issue stores the smaller of the
  runtime end and deadline, JobRun::renew reuses that ceiling. Mutants drop
  each bound. deadline_vector covers a queued lease and its heartbeat.
  Times are relative to dispatch. We overapproximate ledger scheduling by
  allowing arbitrary reissues and retain only the probe fence, abstracting
  terminal status, retries and cleanup. Admission uses the seal time.
  A4 A crash and reopen advances the recovery epoch; the platform's own
     proofs cover that (`RecoveryEpoch` in worth-home).
  Reachability: `fenced_admission_is_reachable` lands attempt 2's lease,
  and refuses attempt 1's, attempt 2's after a reopen and after a probe
  fenced it; `fencedVector` is the production table.

Modeled Rust paths: crates/worth-jobs/src/lease.rs,
  crates/worth-jobs/src/admit.rs, crates/worth-jobs/src/record.rs.

  Inner::gate checks signed origin against the job and Inner::land switches
  to that origin (crates/worth-jobs/src/admit.rs). target_branch denotes the requested destination,
  not a second signed field. feature_branch_isolation drops the equality in
  the branch mutant. JobRun::cancel (crates/worth-jobs/src/record/control.rs) removes running
  standing immediately (cancelled_job_never_admits, cancellation mutant).
  isolation_vector exercises both directions and a cancelled live lease.

Unmodeled Rust paths: branch access and rewind fencing (crates/worth-jobs/tests/suite/feature_jobs.rs),
  signature verification (HybridSig in SsoSoundness),
  the agent's standing and delegations (crates/worth-jobs/src/admit.rs,
  checked by the worth-jobs authority suite), staged intakes
  (StagingQuarantine.lean).

Rust witnesses:
  crates/worth-jobs/tests/suite/formal_vectors.rs::a_lease_is_admitted_as_the_lean_model_admits_it
  crates/worth-jobs/tests/suite/formal_vectors.rs::live_and_cancelled_results_stay_on_the_signed_branch_as_in_lean
  crates/worth-jobs/tests/suite/formal_vectors.rs::renewal_replaces_the_deadline_and_stops_at_the_lean_ceiling
  crates/worth-jobs/tests/suite/feature_jobs.rs::lost_access_and_deletion_refuse_identically_even_after_name_reuse
  crates/worth-jobs/tests/suite/feature_jobs.rs::undo_of_the_emitting_commit_refuses_the_pending_job
-/

namespace FencedAdmission

structure Host where
  home : Nat
  epoch : Nat
  deriving DecidableEq, Repr

structure Lease where
  origin : Nat
  target_branch : Nat
  home : Nat
  epoch : Nat
  generation : Nat
  expiresAt : Nat
  deriving DecidableEq, Repr

structure Run where
  running : Bool
  attempt : Nat
  fenced : Nat
  expiresAt : Nat
  deriving DecidableEq, Repr

/-- `JobLeaseToken::verify`: the lease names this home at its epoch. -/
def verify (host : Host) (lease : Lease) : Bool :=
  lease.home == host.home && lease.epoch == host.epoch

/-- `JobRun::require_live`. -/
def requireLive (run : Run) (lease : Lease) : Bool :=
  run.running && run.attempt == lease.generation && decide (run.fenced < lease.generation) &&
    run.expiresAt == lease.expiresAt && lease.origin == lease.target_branch

/-- Whether an admission at `now` of `lease` lands. -/
def admits (host : Host) (run : Run) (lease : Lease) (now : Nat) : Bool :=
  verify host lease && decide (now < lease.expiresAt) && requireLive run lease

/-- `JobRun::issue`: the next attempt, its lease and the run it leaves. -/
def issue (host : Host) (run : Run) (now span : Nat) (branch : Nat := 0) : Lease × Run :=
  let next := run.attempt + 1
  ({ origin := branch, target_branch := branch, home := host.home, epoch := host.epoch, generation := next, expiresAt := now + span },
   { run with running := true, attempt := next, expiresAt := now + span })

/-- `JobRun::probe` of generation `g` at `now`: an expired attempt is fenced. -/
def probe (run : Run) (g now : Nat) : Run :=
  if run.attempt == g && run.expiresAt ≤ now then { run with fenced := max run.fenced g } else run

theorem fenced_admission_matches_active_generation (host : Host) (run : Run) (lease : Lease)
    (now : Nat) (landed : admits host run lease now = true) :
    lease.home = host.home ∧ lease.epoch = host.epoch ∧ run.running = true ∧
      lease.generation = run.attempt ∧ run.fenced < run.attempt ∧ now < run.expiresAt := by
  simp only [admits, verify, requireLive, Bool.and_eq_true, beq_iff_eq, decide_eq_true_eq]
    at landed
  obtain ⟨⟨⟨home, epoch⟩, unexpired⟩, ⟨⟨⟨running, attempt⟩, fence⟩, expires⟩, _⟩ := landed
  exact ⟨home, epoch, running, attempt.symm, attempt ▸ fence, expires ▸ unexpired⟩

theorem a_superseded_attempt_never_lands (host : Host) (run : Run) (lease : Lease) (now : Nat)
    (superseded : lease.generation < run.attempt) :
    admits host run lease now = false := by
  cases landed : admits host run lease now
  · rfl
  · have := (fenced_admission_matches_active_generation host run lease now landed).2.2.2.1
    omega

theorem a_fenced_attempt_never_lands (host : Host) (run : Run) (lease : Lease) (now later : Nat)
    (expired : run.expiresAt ≤ now) :
    admits host (probe run lease.generation now) lease later = false := by
  cases landed : admits host (probe run lease.generation now) lease later
  · rfl
  · have facts := fenced_admission_matches_active_generation host _ lease later landed
    by_cases same : run.attempt = lease.generation
    · simp [probe, same, expired] at facts
      omega
    · simp [probe, same] at facts
      omega

theorem feature_branch_isolation (h : Host) (r : Run) (l : Lease) (now : Nat)
    (different : l.origin ≠ l.target_branch) : admits h r l now = false := by
  simp [admits, requireLive, different]

def cancel (r : Run) : Run := { r with running := false }

theorem cancelled_job_never_admits (h : Host) (r : Run) (l : Lease) (now : Nat) :
    admits h (cancel r) l now = false := by
  simp [admits, requireLive, cancel]

def host : Host := ⟨7, 1⟩
def reopened : Host := ⟨7, 2⟩
def first : Lease × Run := issue host ⟨false, 0, 0, 0⟩ 10 60
def second : Lease × Run := issue host (probe first.2 1 70) 70 60

theorem fenced_admission_is_reachable :
    admits host second.2 second.1 80 = true ∧
    admits host second.2 first.1 80 = false ∧
    admits reopened second.2 second.1 80 = false ∧
    admits host (probe second.2 2 130) second.1 80 = false := by
  decide

/-- How an admission at `now` of `lease` answers: 2 refused by
`JobLeaseToken::verify`, 3 expired, 4 not the live attempt, 1 landed. -/
def verdict (host : Host) (run : Run) (lease : Lease) (now : Nat) : UInt8 :=
  if !verify host lease then 2
  else if !decide (now < lease.expiresAt) then 3
  else if !requireLive run lease then 4
  else 1

theorem a_verdict_lands_exactly_when_admitted (host : Host) (run : Run) (lease : Lease)
    (now : Nat) : verdict host run lease now = 1 ↔ admits host run lease now = true := by
  unfold verdict admits
  cases verify host lease <;> cases requireLive run lease <;> by_cases h : now < lease.expiresAt <;>
    simp [h]

/-- Live, superseded, after a reopen, expired. -/
def fencedVector : Array UInt8 :=
  #[1,3,2,3]

theorem fenced_vector :
    [verdict host second.2 second.1 80, verdict host second.2 first.1 80,
      verdict reopened second.2 second.1 80, verdict host second.2 second.1 130] =
      fencedVector.toList := by
  decide

def renew (h : Host) (r : Run) (l : Lease) (now span cap : Nat) : Option (Lease × Run) :=
  if admits h r l now then
    let expiry := max r.expiresAt (min cap (now + span))
    some ({ l with expiresAt := expiry }, { r with expiresAt := expiry })
  else none

theorem renewal_bounds (h : Host) (r : Run) (l : Lease) (now span cap : Nat)
    (l' : Lease) (r' : Run) (valid : r.expiresAt ≤ cap)
    (issued : renew h r l now span cap = some (l', r')) :
    admits h r l now = true ∧ l'.generation = l.generation ∧
    r'.attempt = r.attempt ∧ l'.expiresAt = r'.expiresAt ∧
    r.expiresAt ≤ r'.expiresAt ∧ r'.expiresAt ≤ cap := by
  unfold renew at issued
  split at issued
  · rename_i active
    simp only [Option.some.injEq, Prod.mk.injEq] at issued
    obtain ⟨rfl, rfl⟩ := issued
    simp [active]
    omega
  · contradiction

def renewalVector : Array UInt8 := #[4,1,3,0,0]

def observations : List UInt8 :=
  match renew host first.2 first.1 55 60 100 with
  | none => []
  | some (l,r) =>
    [verdict host r first.1 55, verdict host r l 80, verdict host r l 100,
     if (renew host r first.1 55 60 100).isSome then 1 else 0,
     if (renew host {r with running := false} l 80 60 100).isSome then 1 else 0]

theorem renewal_vector : observations = renewalVector.toList := by decide

/-- The attempt ceiling travels with the run between heartbeats. -/
structure TimedRun where
  run : Run
  untilTime : Nat

inductive Event where
  | issue (now span runtime : Nat)
  | renew (lease : Lease) (now span : Nat)
  | probe (generation now : Nat)

def pending : TimedRun := ⟨⟨false, 0, 0, 0⟩, 0⟩

def step (h : Host) (deadline : Nat) (s : TimedRun) : Event → TimedRun
  | .issue now span runtime =>
    if now ≥ deadline then { s with run := cancel s.run }
    else
      let cap := min (now + runtime) deadline
      let issued := issue h s.run now (min span (cap - now))
      ⟨issued.2, cap⟩
  | .renew l now span =>
    match renew h s.run l now span s.untilTime with
    | none => s
    | some (_, r) => { s with run := r }
  | .probe g now => { s with run := probe s.run g now }

private def bounded (d : Nat) (s : TimedRun) : Prop :=
  s.run.expiresAt ≤ s.untilTime ∧ s.untilTime ≤ d

private theorem step_bounded (h : Host) (d : Nat) (s : TimedRun) (e : Event)
    (ok : bounded d s) : bounded d (step h d s e) := by
  unfold bounded at *
  cases e with
  | issue now span runtime =>
    simp only [step]
    split
    · exact ok
    · simp only [issue]
      omega
  | renew l now span =>
    simp only [step]
    split
    · exact ok
    · rename_i l' r' issued
      exact ⟨(renewal_bounds h s.run l now span s.untilTime l' r' ok.1 issued).2.2.2.2.2, ok.2⟩
  | probe g now =>
    simp only [step, probe]
    split <;> exact ok

theorem admitted_before_deadline (h : Host) (d : Nat) (events : List Event) (l : Lease) (t : Nat)
    (lands : admits h (events.foldl (step h d) pending).run l t = true) : t < d := by
  have preserved (s : TimedRun) (ok : bounded d s) :
      bounded d (events.foldl (step h d) s) := by
    clear lands
    induction events generalizing s with
    | nil => exact ok
    | cons e es ih => exact ih _ (step_bounded h d s e ok)
  have bounds := preserved pending ⟨Nat.le_refl _, Nat.zero_le _⟩
  exact Nat.lt_of_lt_of_le (fenced_admission_matches_active_generation h _ l t lands).2.2.2.2.2
    (Nat.le_trans bounds.1 bounds.2)

def deadlineVector : Array UInt8 := #[1,3,3,3]

def deadlineObservations : List UInt8 :=
  let initial := step host 60 pending (.issue 30 60 43200)
  let lease := { first.1 with expiresAt := initial.run.expiresAt }
  let after := step host 60 initial (.renew lease 40 60)
  let renewed := { lease with expiresAt := after.run.expiresAt }
  [verdict host initial.run lease 59, verdict host initial.run lease 60,
   verdict host after.run renewed 60, verdict host after.run renewed 80]

theorem deadline_vector : deadlineObservations = deadlineVector.toList := by decide

def isolationVector : Array UInt8 := #[1,0,0,0]

def isolation : List UInt8 :=
  let (l,r) := issue host ⟨false,0,0,0⟩ 10 60 1
  [admits host r l 11, admits host r {l with target_branch := 0} 11,
   admits host first.2 {first.1 with target_branch := 1} 11,
   admits host (cancel r) l 11].map Bool.toUInt8

theorem isolation_vector : isolation = isolationVector.toList := by decide

structure Frame where
  history : List Bool
  candidate : Bool
  intake : Bool
  authority : Bool

def holds (f : Frame) : Prop :=
  (∀ step ∈ f.history, step = true) ∧ f.candidate = true ∧ f.authority = true

def applicable (f : Frame) : Bool :=
  f.history.all id && f.candidate && f.authority

/-- An undo of the newest commit since the ask. -/
def undo (f : Frame) : Frame := { f with history := f.history.dropLast }

theorem an_undone_edit_is_forgotten (f : Frame) (step : Bool) :
    applicable (undo { f with history := f.history ++ [step] }) = applicable f := by
  simp [undo, applicable]

def direct (h : Host) (r : Run) (l : Lease) (atTime : Nat) (f : Frame) : Bool :=
  admits h r l atTime && applicable f

def land (waiting approved _transport : Bool) (f : Frame) : Bool :=
  waiting && approved && applicable f

theorem admitted_answer_holds (h : Host) (r : Run) (l : Lease) (t : Nat) (f : Frame)
    (ok : direct h r l t f = true) : admits h r l t = true ∧ holds f := by
  simpa [direct, applicable, holds, List.all_eq_true, and_assoc] using ok

theorem landed_intake_answer_holds (w a live : Bool) (f : Frame)
    (ok : land w a live f = true) : w = true ∧ a = true ∧ holds f := by
  simpa [land, applicable, holds, List.all_eq_true, and_assoc] using ok

-- Observable changes in a publication frame: MAIN gained the result,
-- the intake closed, and its waiting record was settled.
def publication (w a live : Bool) (f : Frame) : Bool × Bool × Bool :=
  if land w a live f then (true, true, true) else (false, false, false)

theorem quarantineAtomic (w a live : Bool) (f : Frame) :
    publication w a live f = (land w a live f, land w a live f, land w a live f) := by
  unfold publication
  cases land w a live f <;> rfl

theorem transport_independent (w a : Bool) (f : Frame) :
    land w a false f = land w a true f := by rfl

def answerVector : Array UInt8 := #[1,0,1,1,0,0,0]
def answerObservations : List UInt8 :=
  let clean : Frame := ⟨[true], true, true, true⟩
  let aba := { clean with history := [true, false, true] }
  let undone := undo { clean with history := [true, false] }
  [direct host first.2 first.1 11 clean, direct host first.2 first.1 11 aba,
   direct host first.2 first.1 11 undone,
   land true true false clean, land true true false aba,
   land true true false { clean with candidate := false },
   land true true false { clean with authority := false }].map Bool.toUInt8

theorem answer_vector : answerObservations = answerVector.toList := by decide

end FencedAdmission
