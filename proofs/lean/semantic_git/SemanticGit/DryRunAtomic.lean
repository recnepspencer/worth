/-!
# `DryRunAtomic` (Inv 12)

A dry run first records the program it is for in the Home's fork catalog
(`admit_candidate_record`),
then adopts that program on the fork's branch in one publication, and voids
the record only when the publication certainly did not happen. The branch
admits adopting a program only while the catalog names it. Reopening reads
the program the branch runs (`select_candidate`): the recorded program means the run happened and
the fork opens only as a dry run; the original program means it did not, and
the stale record is voided. A crash at any barrier therefore reopens either
the intact first program or the fully admitted successor, never both and never
a mixture.

proof-mirror: workspaces/worth-query/crates/worth-query-host/src/application_home/environment_fork/dry_run.rs:141-217 sha256:77d98e74441105343fccd4df8732981088e9759d8d49e6bac16aef51559cc614
proof-mirror: workspaces/worth-query/crates/worth-query-host/src/application_home/environment_fork/dry_run.rs:261-303 sha256:40ea42496bbffaf51dbd2d3cdf26b4b8bf2e110c604cfc8432543cd709cf0523
proof-mirror: workspaces/worth-query/crates/worth-query-host/src/application_home/environment_fork/session_branches.rs:46-128 sha256:5c8b202a7426907b07e612fe701b639d69709c0fd2917328b3a73e0cc2ec2b35
proof-mirror: workspaces/worth-query/crates/worth-query-host/src/application_home/environment_fork/environments.rs:279-292 sha256:2b60b5057956e5fa5a931bf3bb0c3f0df8c45336ff30d803267c401a23b8ed8b
proof-mirror: workspaces/worth-query/crates/worth-query-host/src/application_home/environment_fork/environments/overlay_store/mod.rs:41-58 sha256:c6a84d86c484a2e7cd6e24076280fbbc68c7b9ec4401e7a25c5bdf62e1299412
proof-mirror: workspaces/worth-query/crates/worth-query-host/src/application_home/home_forks/ledger.rs:108-112 sha256:173c211e4df031b19828f553fae9e2531dbfab16d2d9791a70d6c36193b4445e
proof-mirror: workspaces/worth-query/crates/worth-query-host/src/application_home/home_forks/ledger.rs:241-248 sha256:e68f1f4d8fa539afaa2f69db306a0d92a3e861fd731b5450a3fd7ce06b0fd4fb
proof-mirror: workspaces/worth-query/crates/worth-query-host/src/application_home/home_forks/candidate_checkpoint/mod.rs:50-92 sha256:57cbce2aaa12e35e4aa24bd606fc7e049717ba65fb054ea9c90e2e87b2d1c03e
proof-mirror: workspaces/worth-query/crates/worth-query-host/src/application_home/home_forks/ledger.rs:190-193 sha256:6cf59cabfa6d39085d32611dabf0cad548bbab290c72f3392c0da06e0289df45
-/

namespace SemanticGit.DryRunAtomic

/-- What survives a crash: the catalog's dry-run target and the program the
fork's branch selects. -/
structure Durable where
  target : Option Nat
  selected : Nat
  deriving DecidableEq, Repr

/-- One durable step a dry run, or a reopening, takes. -/
inductive Step where
  /-- `prepare_dry_run`, after the fork was seen to run the Home's program. -/
  | prepare (successor : Nat)
  /-- The branch adopts a program in one publication. -/
  | publish (program : Nat)
  /-- `void_dry_run`, once the publication certainly did not land. -/
  | void
  deriving DecidableEq, Repr

/-- `admit_candidate_record`: a run is prepared only when none is pending,
and voided only when one is. -/
def admitCandidateRecord (pending prepare : Bool) : Bool :=
  prepare != pending

/-- `program_adoption_admitted`: production adopts freely; a fork's working
branch adopts only its recorded dry-run target, and its origin never. -/
def programAdoptionAdmitted (governed isOrigin published recordedTarget : Bool) : Bool :=
  !governed || (!isOrigin && published && recordedTarget)

/-- The step as the catalog and the branch admit it; a refused step changes
nothing. `owned` is the program the Home runs; `into_dry_run` prepares only a
successor, on a fork seen to run `owned`, and voids only a publication that
certainly did not land. -/
def Durable.step (owned : Nat) (state : Durable) : Step → Durable
  | .prepare successor =>
    if admitCandidateRecord state.target.isSome true ∧ state.selected = owned ∧
        successor ≠ owned then
      { state with target := some successor }
    else state
  | .publish program =>
    if programAdoptionAdmitted true false true (state.target = some program) then
      { state with selected := program }
    else state
  | .void =>
    if admitCandidateRecord state.target.isSome false ∧ state.selected = owned then
      { state with target := none }
    else state

def run (owned : Nat) (steps : List Step) : Durable :=
  steps.foldl (Durable.step owned) ⟨none, owned⟩

inductive Opened where
  | intact
  | dryRunOnly
  | migrationUnsettled
  deriving DecidableEq, Repr

/-- `CandidateSelection`. -/
inductive Selection where
  | predecessor | successor | voidInterrupted | unsettled
  deriving DecidableEq, Repr

/-- `select_candidate`. -/
def selectCandidate (prepared runsTarget runsPredecessor : Bool) : Selection :=
  if prepared && runsTarget then .successor
  else if runsPredecessor then (if prepared then .voidInterrupted else .predecessor)
  else .unsettled

/-- `open_fork`: what the reopened fork is, and the catalog after it voids a
run that stopped before its publication. -/
def openFork (owned : Nat) (state : Durable) : Opened × Durable :=
  match selectCandidate state.target.isSome (state.target = some state.selected)
      (state.selected = owned) with
  | .successor => (.dryRunOnly, state)
  | .predecessor => (.intact, state)
  | .voidInterrupted => (.intact, { state with target := none })
  | .unsettled => (.migrationUnsettled, state)

/-- `open_dry_run`: the branch is read only for a run to `successor`. -/
def openDryRun (owned successor : Nat) (state : Durable) : Bool :=
  let prepared := state.target = some successor
  selectCandidate prepared (prepared && state.selected = successor)
      (prepared && state.selected = owned) == .successor

@[simp] theorem admitCandidateRecord_prepare (pending : Bool) :
    admitCandidateRecord pending true = !pending := by cases pending <;> rfl

@[simp] theorem admitCandidateRecord_void (pending : Bool) :
    admitCandidateRecord pending false = pending := by cases pending <;> rfl

@[simp] theorem programAdoptionAdmitted_working (recorded : Bool) :
    programAdoptionAdmitted true false true recorded = recorded := by cases recorded <;> rfl

/-- The kernel's selection, read as the reopening's cases. -/
theorem openFork_cases (owned : Nat) (state : Durable) :
    openFork owned state =
      match state.target with
      | none => (if state.selected = owned then .intact else .migrationUnsettled, state)
      | some target =>
        if state.selected = target then (.dryRunOnly, state)
        else if state.selected ≠ owned then (.migrationUnsettled, state)
        else (.intact, { state with target := none }) := by
  obtain ⟨target, selected⟩ := state
  cases target with
  | none => by_cases h : selected = owned <;> simp [openFork, selectCandidate, h]
  | some target =>
    by_cases same : selected = target
    · subst same; simp [openFork, selectCandidate]
    · by_cases first : selected = owned
      · have other : target ≠ owned := fun h => same (first.trans h.symm)
        simp [openFork, selectCandidate, first, other, Ne.symm other]
      · simp [openFork, selectCandidate, same, first, Ne.symm same]

theorem openDryRun_cases (owned successor : Nat) (state : Durable) :
    openDryRun owned successor state = (state.target = some successor && state.selected = successor) := by
  by_cases prepared : state.target = some successor <;>
    by_cases runs : state.selected = successor <;>
    by_cases first : state.selected = owned <;>
    simp [openDryRun, selectCandidate, prepared, runs, first] <;> simp_all

/-- Every reachable durable state records only a successor, and runs either
the first program or exactly the program its record names. -/
def Consistent (owned : Nat) (state : Durable) : Prop :=
  (∀ target, state.target = some target → target ≠ owned) ∧
    (state.selected = owned ∨ state.target = some state.selected)

theorem step_consistent (owned : Nat) (state : Durable) (step : Step)
    (consistent : Consistent owned state) : Consistent owned (state.step owned step) := by
  obtain ⟨successorOnly, runs⟩ := consistent
  cases step with
  | prepare successor =>
    simp only [Durable.step, admitCandidateRecord_prepare, Bool.not_eq_true',
      Option.isSome_eq_false_iff, Option.isNone_iff_eq_none]
    split
    · rename_i guard
      exact ⟨by simp [guard.2.2], .inl guard.2.1⟩
    · exact ⟨successorOnly, runs⟩
  | publish program =>
    simp only [Durable.step, programAdoptionAdmitted_working, decide_eq_true_eq]
    split
    · rename_i recorded
      exact ⟨by simpa using successorOnly, .inr (by simpa using recorded)⟩
    · exact ⟨successorOnly, runs⟩
  | void =>
    simp only [Durable.step, admitCandidateRecord_void]
    split
    · rename_i guard
      exact ⟨by simp, .inl guard.2⟩
    · exact ⟨successorOnly, runs⟩

theorem run_consistent (owned : Nat) (steps : List Step) : Consistent owned (run owned steps) := by
  unfold run
  suffices ∀ state, Consistent owned state →
      Consistent owned (steps.foldl (Durable.step owned) state) from
    this _ ⟨by simp, .inl rfl⟩
  induction steps with
  | nil => intro state h; exact h
  | cons step rest ih =>
    intro state h
    exact ih _ (step_consistent owned state step h)

/-- A crash after any prefix of any sequence of dry-run steps reopens exactly
one generation: the intact first program, which does not open as a dry run,
or the admitted successor, which opens only as one. -/
theorem DryRunAtomic (owned : Nat) (steps : List Step) :
    ((openFork owned (run owned steps)).1 = .intact ∧
        ∀ successor, successor ≠ owned → openDryRun owned successor (run owned steps) = false) ∨
      ((openFork owned (run owned steps)).1 = .dryRunOnly ∧
        ∃ successor, successor ≠ owned ∧ openDryRun owned successor (run owned steps) = true) := by
  obtain ⟨successorOnly, runs⟩ := run_consistent owned steps
  generalize run owned steps = state at successorOnly runs ⊢
  rcases runs with first | recorded
  · left
    refine ⟨?_, fun successor other => by simp [openDryRun_cases, first, Ne.symm other]⟩
    rw [openFork_cases]
    split
    · simp [first]
    · rename_i target named
      have other : target ≠ owned := successorOnly target named
      simp [first, Ne.symm other]
  · right
    have other : state.selected ≠ owned := successorOnly _ recorded
    exact ⟨by simp [openFork_cases, recorded], state.selected, other,
      by simp [openDryRun_cases, recorded]⟩

/-- Reopening voids a run that stopped before its publication, and the fork
then reopens intact with nothing recorded. -/
theorem stopped_run_reopens_intact (owned successor : Nat) (other : successor ≠ owned) :
    openFork owned (run owned [.prepare successor]) = (.intact, ⟨none, owned⟩) ∧
      openDryRun owned successor (run owned [.prepare successor]) = false := by
  simp [run, Durable.step, openFork_cases, openDryRun_cases, other, Ne.symm other]

/-- A published run reopens only as the dry run, however often. -/
theorem published_run_reopens_as_dry_run (owned successor : Nat) (other : successor ≠ owned) :
    (openFork owned (run owned [.prepare successor, .publish successor])).1 = .dryRunOnly ∧
      openDryRun owned successor (run owned [.prepare successor, .publish successor]) = true := by
  simp [run, Durable.step, openFork_cases, openDryRun_cases, other]

/-- A publication that left a program neither run would name, the mixture an
unatomic adoption could leave, reopens as neither: no such state is reachable. -/
theorem mixed_generation_is_unreachable (owned successor mixed : Nat)
    (notFirst : mixed ≠ owned) (notSuccessor : mixed ≠ successor) (steps : List Step) :
    run owned steps ≠ ⟨some successor, mixed⟩ := by
  intro reached
  have := (run_consistent owned steps).2
  rw [reached] at this
  simp at this
  omega

theorem mixed_generation_opens_as_neither :
    (openFork 1 ⟨some 2, 3⟩).1 = .migrationUnsettled ∧ openDryRun 1 2 ⟨some 2, 3⟩ = false := by
  decide

end SemanticGit.DryRunAtomic
