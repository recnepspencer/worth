import SemanticGit.Conformance.Custody

/-! The fork environment traces of the worth-query courts: what a fork reopens
as after a dry run stopped at each barrier (`fork_dry_run::reopen_trace`), and
whether an impersonated principal acts in a fork for every standing of its
ceiling (`rebac_eligibility_dx::fork_ceiling_trace`). -/
namespace SemanticGit.Conformance.Environments

open Lean SemanticGit.Conformance.Custody

open SemanticGit.DryRunAtomic in
def openedWord : Opened → String
  | .intact => "intact"
  | .dryRunOnly => "dry_run_only"
  | .migrationUnsettled => "migration_unsettled"

open SemanticGit.DryRunAtomic in
def stepNamed : String → Except String Step
  | "prepare" => pure (.prepare 2)
  | "publish" => pure (.publish 2)
  | "void" => pure .void
  | other => throw s!"unknown dry-run step {other}"

open SemanticGit.DryRunAtomic in
/-- One reopening after the barrier `steps` reached, the Home running program
`1` and the run naming `2`: asked first whether it is a dry run, then twice
what the fork opens as. -/
def checkDryRun (line : String) : Except String String := do
  let j ← Json.parse line
  let steps ← (← (← j.getObjVal? "steps").getArr?).toList.mapM fun step => do
    stepNamed (← step.getStr?)
  let state := run 1 steps
  let dryRun ← (← j.getObjVal? "dry_run").getBool?
  if dryRun ≠ openDryRun 1 2 state then throw s!"{line}: model dry run {openDryRun 1 2 state}"
  let [first, again] ← (← (← j.getObjVal? "opened").getArr?).toList.mapM Json.getStr?
    | throw "a fork is opened twice"
  let (opened, state) := openFork 1 state
  if first ≠ openedWord opened then throw s!"{line}: model opens {openedWord opened}"
  let (reopened, _) := openFork 1 state
  if again ≠ openedWord reopened then throw s!"{line}: model reopens {openedWord reopened}"
  return (← (← j.getObjVal? "case").getStr?)

open SemanticGit.ForkGrantCeiling in
/-- One decision of Alice (`9`) in a fork whose origins, from the fork out to
its ancestors, are branches `1, 2, …`, all forked by the administrator (`5`). -/
def checkCeiling (line : String) : Except String (Bool × Bool) := do
  let j ← Json.parse line
  let origins ← (← (← j.getObjVal? "origins").getArr?).toList.mapM Json.getBool?
  let flag := fun (key : String) => do (← j.getObjVal? key).getBool?
  let production ← flag "production"
  let forker ← flag "forker"
  let local_ ← flag "local"
  let answer := fun (holds : Bool) => if holds then Answer.grants else .withholds
  let permits : Basis → Subject → Answer
    | .origin branch, .acting => answer (origins.getD (branch - 1) false)
    | .production, .acting => answer production
    | .production, .forker _ => answer forker
    | _, _ => .withholds
  let environment : Environment :=
    ⟨(List.range origins.length).map (· + 1), List.replicate origins.length 5⟩
  let model := admitted local_ environment 9 permits fun principal => .ok (some principal)
  let approves ← flag "approves"
  if approves ≠ model then throw s!"{line}: model {model}"
  return (approves, origins.length > 1)

/-- The two environment traces in `dir`. Every barrier, both generations, an
admitted and a refused decision, and a nested fork must appear. -/
def check (dir : String) : IO (Except String Nat) := do
  let dryRuns ← nonEmptyLines s!"{dir}/dry_run.ndjson"
  let ceilings ← nonEmptyLines s!"{dir}/fork_ceiling.ndjson"
  return do
    let cases ← dryRuns.mapM checkDryRun
    for case in ["untouched", "stopped", "refused", "published"] do
      if !cases.contains case then throw s!"no dry run reopened {case}"
    let decisions ← ceilings.mapM checkCeiling
    if !decisions.any (·.1) || decisions.all (·.1) then
      throw "ceiling trace lacks an admitted or a refused decision"
    if !decisions.any (·.2) then throw "ceiling trace lacks a nested fork"
    return dryRuns.length + ceilings.length

end SemanticGit.Conformance.Environments
