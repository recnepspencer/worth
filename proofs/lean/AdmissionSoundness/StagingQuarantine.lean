/-
Why a staged job's admission never changes `MAIN`: its result lands on an
intake branch, and the agent that lands it can commit nothing on `MAIN`.

Conformance: `verdictVector` is what `PluginManifest::new` answers a
manifest of one entry, for each ability in `abilities`, on `MAIN`, on
another branch and on a scope, admitted directly and then staged: 0
accepted, 1 over-privileged, 2 refused. The worth-jobs suite
(`crates/worth-jobs/tests/suite/formal_vectors.rs`) parses the list from
this file and compares it with production, and `verdict_vector` proves
the model produces it.
-/

/- Assumptions & Code-Path Map
Scope: MAIN is the fixed target for the admission theorem. The same
quarantine check takes a feature origin in production. Plugin manifest
vectors specifically concern MAIN. Origin selection, protection and
record settlement are exercised by crates/worth-jobs/tests/suite/feature_jobs.rs and crates/worth-jobs/tests/suite/staging_races.rs.
System guarantee: a staged admission whose agent passed the quarantine
check lands on its intake, never on `MAIN`, and its agent holds no right
that commits or writes on `MAIN` (`quarantined_job_cannot_touch_main`); a
staged plugin's manifest installs only grants that pass that check
(`a_staged_manifest_installs_a_quarantined_agent`).

Assumptions:
  A1 A staged result is admitted on the intake branch its job, attempt and
     result name, forked from `MAIN` under a fresh branch id, so never
     `MAIN` itself: `JobHost::complete` (crates/worth-jobs/src/admit.rs) and the
     intake fork in crates/worth-jobs/src/staging.rs. Mutant: the staged
     result written to `MAIN`.
  A2 Before each staged admission, `require_quarantined`
     (crates/worth-jobs/src/staging.rs) refuses an agent any allow
     reaching it on `MAIN` holds one of `ESCAPES` (crates/worth-jobs/src/staging.rs).
     Mutant: the check dropped.
  A3 A manifest holding a branch lifecycle right on a scope or entity is
     refused before anything else is checked; a staged plugin's manifest
     is refused any right in `ADMIN` and, on `MAIN`, any in `WRITES_MAIN`,
     all in crates/worth-jobs/src/plugin/manifest.rs (`escalates`), and
     its install grants exactly its entries. Mutants: the staged plugin's
     write on `MAIN` let through, a lifecycle right on a scope let
     through.
  A4 Committing on a branch needs `Commit` or `Write` there; group grants
     reach the agent as its own (`grants_reaching`), and denies only
     narrow, so they are not modelled.
  Reachability: `a_staged_admission_is_reachable` lands a staged result
  of an agent with `Enter` and `Read` on `MAIN` on intake 5, while an
  agent holding `Commit` on `MAIN` is refused; `verdictVector` is the
  production table.

Modeled Rust paths: crates/worth-jobs/src/admit.rs,
  crates/worth-jobs/src/staging.rs, crates/worth-jobs/src/plugin/manifest.rs.

Unmodeled Rust paths: intake capacity, quorum approval and landing an
  intake on `MAIN` (crates/worth-jobs/tests/suite/staging_recovery.rs and
  the dst-court `job_admission_dst` simulator).

Rust witnesses:
  crates/worth-jobs/tests/suite/formal_vectors.rs::a_one_entry_manifest_is_judged_as_the_lean_model_judges_it
  crates/worth-jobs/tests/suite/feature_jobs.rs::only_an_authorized_feature_dispatches_and_its_reissued_lease_writes_there
  crates/worth-jobs/tests/suite/feature_jobs.rs::an_intake_can_land_only_on_its_recorded_feature_under_current_protection
  crates/worth-jobs/tests/suite/staging_races.rs::a_protected_target_only_receives_the_recorded_result_by_reviewed_merge
  crates/worth-jobs/tests/suite/staging_recovery.rs::a_crash_anywhere_in_a_staged_completion_leaves_one_intake_and_one_result
  crates/worth-jobs/tests/suite/staging_recovery.rs::a_crashed_attempts_orphan_never_holds_the_only_slot_against_the_next
-/

namespace StagingQuarantine

inductive Ability where
  | enter | read | readSensitive | reveal | commit | write | merge | approve | fork | protect
  | breakGlass | delete
  deriving DecidableEq, Repr

/-- What a grant reaches: a branch, or a scope of rows. -/
inductive Target where
  | branch (id : Nat)
  | scope (key : Nat)
  deriving DecidableEq, Repr

/-- `MAIN`'s branch id. -/
def main : Nat := 0

/-- What a staged agent may hold on `MAIN` no allow of. -/
def escapes : List Ability := [.commit, .write, .merge, .approve, .protect, .breakGlass]

/-- What no plugin may hold anywhere, and what a staged one may not hold on `MAIN`. -/
def admin : List Ability := [.merge, .approve, .fork, .protect, .breakGlass, .delete]
def writesMain : List Ability := [.commit, .write]

/-- `Rights::BRANCH_LIFECYCLE`: what only a branch grant may hold. -/
def lifecycle : List Ability :=
  [.enter, .commit, .merge, .approve, .fork, .protect, .breakGlass, .delete]

structure Grant where
  holder : Nat
  target : Target
  rights : List Ability
  deriving DecidableEq, Repr

/-- `require_quarantined`: no grant reaching `agent` on `MAIN` holds an escaping right. -/
def quarantined (grants : List Grant) (agent : Nat) : Bool :=
  !grants.any fun g => g.holder == agent && g.target == .branch main && escapes.any (· ∈ g.rights)

/-- Whether `agent` can commit on `branch`. -/
def touches (grants : List Grant) (agent branch : Nat) : Bool :=
  grants.any fun g => g.holder == agent && g.target == .branch branch &&
    (Ability.commit ∈ g.rights || Ability.write ∈ g.rights)

/-- Where an admission lands: a staged one on its intake. -/
def landing (staged : Bool) (intake : Nat) : Nat :=
  if staged then intake else main

/-- One manifest entry: a target and its rights. -/
structure Spec where
  target : Target
  rights : List Ability
  deriving DecidableEq, Repr

/-- `escalates`: a right no plugin may hold, or a staged one's write on `MAIN`. -/
def escalates (spec : Spec) (staged : Bool) : Bool :=
  admin.any (· ∈ spec.rights) ||
    (staged && spec.target == .branch main && writesMain.any (· ∈ spec.rights))

def install (agent : Nat) (specs : List Spec) : List Grant :=
  specs.map fun s => { holder := agent, target := s.target, rights := s.rights }

theorem quarantined_job_cannot_touch_main (grants : List Grant) (agent intake : Nat)
    (checked : quarantined grants agent = true) (forked : intake ≠ main) :
    landing true intake ≠ main ∧ touches grants agent main = false := by
  refine ⟨by simpa [landing] using forked, ?_⟩
  simp only [quarantined, Bool.not_eq_true', List.any_eq_false] at checked
  simp only [touches, List.any_eq_false]
  intro g mem
  have := checked g mem
  simp only [escapes, List.any_cons, List.any_nil, Bool.or_false, Bool.and_eq_true,
    beq_iff_eq, Bool.or_eq_true, decide_eq_true_eq, not_and] at this ⊢
  intro holds rights
  exact this holds (rights.elim Or.inl fun h => Or.inr (Or.inl h))

theorem a_staged_manifest_installs_a_quarantined_agent (agent : Nat) (specs : List Spec)
    (refused : specs.all (fun s => !escalates s true) = true) :
    quarantined (install agent specs) agent = true := by
  simp only [List.all_eq_true, Bool.not_eq_true'] at refused
  simp only [quarantined, install, Bool.not_eq_true', List.any_eq_false, List.mem_map]
  rintro g ⟨s, mem, rfl⟩
  have := refused s mem
  simp only [escalates, admin, writesMain, escapes, List.any_cons, List.any_nil, Bool.or_false,
    Bool.or_eq_false_iff, Bool.and_eq_false_imp, beq_iff_eq, decide_eq_false_iff_not,
    Bool.and_eq_true, Bool.or_eq_true, decide_eq_true_eq, not_and, Bool.true_and] at this ⊢
  rintro ⟨-, onMain⟩ (h | h | h | h | h | h)
  · exact (this.2 onMain).1 h
  · exact (this.2 onMain).2 h
  · exact this.1.1 h
  · exact this.1.2.1 h
  · exact this.1.2.2.2.1 h
  · exact this.1.2.2.2.2.1 h

def reader : List Spec := [⟨.branch main, [.enter, .read]⟩, ⟨.branch 7, [.read, .write]⟩]
def committer : List Spec := [⟨.branch main, [.enter, .commit]⟩]

theorem a_staged_admission_is_reachable :
    reader.all (fun s => !escalates s true) = true ∧
    quarantined (install 3 reader) 3 = true ∧ landing true 5 = 5 ∧
    committer.all (fun s => !escalates s true) = false ∧
    quarantined (install 3 committer) 3 = false := by
  decide

/-- `PluginManifest::new` of one entry: 2 refused (a lifecycle right off a
branch), 1 over-privileged, 0 accepted. -/
def verdict (spec : Spec) (staged : Bool) : UInt8 :=
  let offBranch := match spec.target with
    | .branch _ => false
    | .scope _ => true
  if offBranch && lifecycle.any (· ∈ spec.rights) then 2
  else if escalates spec staged then 1
  else 0

def abilities : List Ability :=
  [.enter, .read, .readSensitive, .reveal, .write, .commit, .merge, .approve, .fork, .protect,
    .breakGlass, .delete]

def targets : List Target := [.branch main, .branch 7, .scope 9]

/-- For each ability, each target, direct and then staged. -/
def verdictVector : Array UInt8 :=
  #[0,0, 0,0, 2,2,
    0,0, 0,0, 0,0,
    0,0, 0,0, 0,0,
    0,0, 0,0, 0,0,
    0,1, 0,0, 0,0,
    0,1, 0,0, 2,2,
    1,1, 1,1, 2,2,
    1,1, 1,1, 2,2,
    1,1, 1,1, 2,2,
    1,1, 1,1, 2,2,
    1,1, 1,1, 2,2,
    1,1, 1,1, 2,2]

theorem verdict_vector :
    (abilities.flatMap fun a => targets.flatMap fun t =>
      [verdict ⟨t, [a]⟩ false, verdict ⟨t, [a]⟩ true]) = verdictVector.toList := by
  decide

end StagingQuarantine
