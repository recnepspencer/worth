import SemanticGit.Conformance.ImpactPreview
import SemanticGit.Conformance.AtomicDerivedSettlement
import SemanticGit.Conformance.SettledUpstream
import SemanticGit.Conformance.WorkspaceUndo
import SemanticGit.Conformance.MergeAlgebra
import SemanticGit.Conformance.Naming
import SemanticGit.Conformance.Environments
import SemanticGit.Conformance.References
import SemanticGit.Conformance.StructuralFootprint

/-!
# Executable Rust ↔ model conformance

Reads NDJSON traces of real Rust. Every line must equal the proved
functions' results.

* `receipt_parents`: the court of worth-court-relational-certification, with
  `WORTH_RECEIPT_PARENTS_TRACE=<path>`. Each line names the door called, the
  ids it was given and the ordered list it returned, or `null` for a refusal.
  Every door must appear, with both a shared and a distinct World projection.
* `as_of_time`: the `frontier_index` court of worth-court-runtime-world, with
  `WORTH_SEMANTIC_GIT_TRACE_DIR=<dir>`. Each line is one index: the frontiers
  published as `[epoch, sequence, observed]`, the pruned sequences, and each
  question with Rust's answer. Every disposition must appear.
* `fork_isolation`: the `environment_isolation` court, in the same directory.
* `merge_base`: the walk tests of worth-runtime-world-history-dag, in the same
  directory. Each line is one history, the commits it no longer retains, and
  each pair of commits with Rust's merge bases and fast-forward relation. Every
  answer of both must appear, with a criss-cross.
* `merge_algebra`: the `conformance_trace` court of worth-court-merge-algebra, in the
  same directory. Each line is one field with every policy's outcome, or the
  outcomes several bases reached with whether they agree. Every outcome of every
  policy must appear.
* `patches`: the `patch_trace` court of worth-court-merge-algebra, in the same
  directory. Each line is one field's edge with every policy's applied and
  compensated outcome, one scope with whether a grant covers it, or one comparison
  with its classification. Every outcome of every policy must appear.
* `parent_edges`: the `parent_edges` court of worth-court-runtime-world, in the same
  directory. Each line is one commit's parent count, the parent named and the edge
  selected. Every answer must appear.
* `workflows`: the `workflow_trace` court of worth-court-merge-algebra, in the same
  directory. Each line is how one instance stands with its verdict, or one piece of
  evidence with whether it is stale, or a pair of read sets with their currency.
  The trace also carries conditional arm transitions, projected rows and output dependency selections.
  Every instance, evidence verdict, read set pair and conditional case must appear.
* `gates`: the `gate_trace` court of worth-court-merge-algebra, in the same
  directory. Each line is one list of reach verdicts with whether a merge stands on
  it and which records are withheld, one grant's standing against its bases, or one
  custody gate's verdict, as well as every edge-retention and merge footprint
  input. Every list up to four, every epoch pair and every verdict must appear.
* `naming_replay`: the rebuilt-row court of worth-relational-lineage, in the same
  directory. Each line is one list of lineage events, in any order and with
  duplicates, and every successor selection the rebuilt row makes.
* `custody <dir>`: the `occurrence_trace_tests` and `session_trace_tests` of
  worth-store-application. Merge occurrences after every history of up to four
  commits, review sessions under competing revisions, and promotion keys under
  every record sequence.
* `references <dir>`: the `protection_trace`, `root_adoption_trace` and
  `retained_parents_trace` courts of worth-court-runtime-world.
* `environments <dir>`: the `fork_dry_run::reopen_trace` court of
  worth-query-court-decl-host-application-graph and the
  `rebac_eligibility_dx::fork_ceiling_trace` court of
  worth-query-court-decl-host-macros.

A checker, not a model: it carries no `proof-mirror:` pin.
-/
open Lean SemanticGit.ReceiptParents

open SemanticGit.ParentEdge in
def edgeName : Except Denial Edge → String
  | .ok .mainline => "mainline"
  | .ok .mergedSource => "merged_source"
  | .error .rootCommit => "root_commit"
  | .error .parentNotNamed => "parent_not_named"
  | .error (.noSuchParent index) => s!"no_such_parent {index}"

def checkEdge (line : String) : Except String String := do
  let j ← Json.parse line
  let parents ← (← j.getObjVal? "parents").getNat?
  let named ← parentId (← j.getObjVal? "named")
  let selected ← (← j.getObjVal? "selected").getStr?
  let model := edgeName (SemanticGit.ParentEdge.selectParent parents named)
  if selected ≠ model then throw s!"{line}: model {model}"
  pure selected

def checkEdges (path : String) : IO (Except String Nat) := do
  let lines := (← IO.FS.lines path).toList.filter (· ≠ "")
  let mut answers : List String := []
  for line in lines do
    match checkEdge line with
    | .ok answer => answers := answer :: answers
    | .error why => return .error why
  let names := ["mainline", "merged_source", "root_commit", "parent_not_named",
    "no_such_parent 1", "no_such_parent 255"]
  if names.all answers.contains then return .ok answers.length
  return .error "parent edge trace omits an answer"

open SemanticGit.WorkflowMerge in
def verdictName : SemanticGit.WorkflowMerge.Verdict → String
  | .keep => "keep"
  | .carry => "carry"
  | .diverged => "diverged"
  | .evidenceStale => "evidence_stale"

def readImages (json : Json) : Except String (List SemanticGit.CausalMergeSoundness.ReadImage) := do
  (← json.getArr?).toList.mapM fun image =>
    match image with
    | .null => pure none
    | other => do
      let bytes ← (← other.getArr?).toList.mapM Json.getNat?
      if bytes.any (· > 255) then throw "read image byte out of range"
      pure (some bytes)

def checkAffectedOutputs (j : Json) (inputGraph : Json) : Except String String := do
  let graph ← inputGraph.getNat?
  let edits ← (← j.getObjVal? "edits").getNat?
  if graph ≥ 64 || edits ≥ 16 then throw "invalid four-output dependency input"
  let actual ← (← (← j.getObjVal? "affected").getArr?).toList.mapM Json.getBool?
  let parents := (List.range 4).map fun node =>
    (List.range node).filter (fun parent => graph.testBit (node * (node - 1) / 2 + parent))
  let changed := (List.range 4).map edits.testBit
  if SemanticGit.CausalMergeSoundness.selectAffectedOutputs changed parents ≠ some actual then
    throw s!"affected outputs disagree on graph {graph} and edits {edits}"
  pure s!"graph {graph} {edits}"

def armId : Json → Except String (Option Nat)
  | .null => pure none
  | value => some <$> value.getNat?

def projectionRows (json : Json) : Except String (List (Nat × Nat)) := do
  (← json.getArr?).toList.mapM fun row => do
    let [arm, id] ← (← row.getArr?).toList.mapM Json.getNat?
      | throw "expected one arm and projection identity per row"
    pure (arm, id)

open SemanticGit.CausalMergeSoundness in
def checkConditionalProjection (j : Json) (previousValue : Json) : Except String String := do
  let previous ← armId previousValue
  let condition ← armId (← j.getObjVal? "condition")
  let selected ← armId (← j.getObjVal? "selected_arm")
  let retired ← armId (← j.getObjVal? "retired_arm")
  let rows ← projectionRows (← j.getObjVal? "rows")
  let kept ← projectionRows (← j.getObjVal? "kept")
  if (selected, retired) ≠ reconcileArm previous condition then
    throw s!"conditional arms disagree for {repr previous}, {repr condition}"
  if kept ≠ retireInactiveArmProjection rows condition then
    throw s!"conditional projection disagrees for {repr rows}, {repr condition}"
  pure s!"conditional {repr previous} {repr condition} {repr rows}"

open SemanticGit.WorkflowMerge in
def checkWorkflow (line : String) : Except String String := do
  let j ← Json.parse line
  if let .ok graph := j.getObjVal? "graph" then
    return ← checkAffectedOutputs j graph
  if let .ok previous := j.getObjVal? "previous_arm" then
    return ← checkConditionalProjection j previous
  if let .ok original := j.getObjVal? "original" then
    let original ← readImages original
    let merged ← readImages (← j.getObjVal? "merged")
    let reported ← (← j.getObjVal? "current").getBool?
    let model := SemanticGit.CausalMergeSoundness.verifyCurrency original merged
    if reported ≠ model then throw s!"{line}: model {model}"
    return s!"currency {repr original} {repr merged}"
  if let .ok verdict := (j.getObjVal? "verdict").bind Json.getStr? then
    let [target, source, converged, displaced, stale] ←
      (← (← j.getObjVal? "sides").getArr?).toList.mapM Json.getBool? | throw "five sides"
    let sides : Sides := ⟨target, source, converged, displaced, stale⟩
    let model := verdictName (decideWorkflow sides)
    if verdict ≠ model then throw s!"{line}: model {model}"
    return s!"{verdict} {repr sides}"
  let [holderStands, otherStands, otherChanged, holderRewrites, otherRewrites, joined, carried,
      approved] ← (← (← j.getObjVal? "evidence").getArr?).toList.mapM Json.getBool?
    | throw "eight standings"
  let evidence : Evidence := ⟨holderStands, otherStands, otherChanged, holderRewrites,
    otherRewrites, joined, carried, approved⟩
  let stale ← (← j.getObjVal? "stale").getBool?
  let model := evidenceStale evidence
  if stale ≠ model then throw s!"{line}: model {model}"
  return s!"stale {repr evidence}"

def checkWorkflows (path : String) : IO (Except String Nat) := do
  let lines := (← IO.FS.lines path).toList.filter (· ≠ "")
  let mut answers : List String := []
  for line in lines do
    match checkWorkflow line with
    | .ok answer => answers := answer :: answers
    | .error why => return .error why
  let distinct := answers.eraseDups
  let instances := distinct.filter (fun answer => !answer.startsWith "stale " && !answer.startsWith "currency " && !answer.startsWith "conditional " && !answer.startsWith "graph ")
  let images : List SemanticGit.CausalMergeSoundness.ReadImage := [none, some [], some [1], some [1, 2]]
  let sets := [[]] ++ images.map (fun image => [image]) ++
    images.flatMap fun image => images.map (fun next => [image, next])
  let complete := sets.all fun original => sets.all fun merged =>
    distinct.contains s!"currency {repr original} {repr merged}"
  let arms : List (Option Nat) := [none, some 0, some 1]
  let projections : List (List (Nat × Nat)) := [[], [(0, 3)], [(1, 4)],
    [(1, 4), (0, 3), (1, 5), (1, 4)]]
  let conditionalComplete := arms.all fun previous => arms.all fun condition =>
    projections.all fun rows => distinct.contains s!"conditional {repr previous} {repr condition} {repr rows}"
  let graphsComplete := (List.range 64).all fun graph =>
    (List.range 16).all fun edits => distinct.contains s!"graph {graph} {edits}"
  if instances.length ≠ 32 || distinct.length ≠ 32 + 256 + 441 + 36 + 1024 ||
      !complete || !conditionalComplete || !graphsComplete then
    return .error "workflow trace omits an instance, standing of evidence, pair of read sets or conditional projection"
  match ["keep", "carry", "diverged", "evidence_stale"].find? fun verdict =>
      !instances.any (·.startsWith verdict) with
  | none => return .ok answers.length
  | some missing => return .error s!"workflow trace omits {missing}"

open SemanticGit.PlatformCustodySoundness in
def custodyName : SemanticGit.PlatformCustodySoundness.Verdict → String
  | .admitted => "admitted"
  | .obligationUnsettled => "obligation_unsettled"
  | .aftermathUnsettled => "aftermath_unsettled"
  | .aftermathCannotRewind => "aftermath_cannot_rewind"
  | .programVersionMismatch => "program_version_mismatch"
  | .externalDispatchUnsettled => "external_dispatch_unsettled"
  | .externalEffectCannotRewind => "external_effect_cannot_rewind"

def boolsAt (j : Json) (key : String) : Except String (List Bool) := do
  (← (← j.getObjVal? key).getArr?).toList.mapM Json.getBool?

open SemanticGit.PlatformCustodySoundness in
def epochAt (j : Json) (key : String) : Except String ProgramEpoch := do
  let [rostered, rank] := (← (← j.getObjVal? key).getArr?).toList | throw "an epoch is two"
  return ⟨← rostered.getBool?, ← rank.getNat?⟩

open SemanticGit.PlatformCustodySoundness in
/-- The model's custody verdict for one line, by which gate it is of. -/
def custodyModel (j : Json) : Except String Verdict := do
  if let .ok target := epochAt j "target" then
    return checkProgramEpoch target (← epochAt j "source")
  if let .ok inFlight := (j.getObjVal? "in_flight").bind Json.getBool? then
    return checkOutboundDispatchSettled inFlight
  if let .ok [targetOpen, sourceOpen] := boolsAt j "obligations" then
    return checkObligationParticipant targetOpen sourceOpen
  if let .ok [targetOpen, sourceOpen] := boolsAt j "aftermath" then
    return checkAftermathSettled targetOpen sourceOpen
  if let .ok [reverting, committed] := boolsAt j "aftermath_rewind" then
    return checkAftermathRewind reverting committed
  let [reverting, sent] ← boolsAt j "rewind" | throw "a rewind is two"
  return checkEffectRewind reverting sent

open SemanticGit.RebacMergeSoundness SemanticGit.StructuralFootprintSoundness in
/-- One line of the gate trace against the proved reach, grant and custody models. -/
def checkGate (line : String) : Except String String := do
  let j ← Json.parse line
  if let .ok reached := boolsAt j "reached" then
    let within ← (← j.getObjVal? "within").getBool?
    let unreached ← (← (← j.getObjVal? "unreached").getArr?).toList.mapM Json.getNat?
    if within ≠ checkSubjectReach reached then throw s!"{line}: model reach differs"
    if unreached ≠ unreachedSubjects reached then throw s!"{line}: model withholds otherwise"
    return s!"reach {reached} {if within then "within" else "insufficient"}"
  if let .ok kept := boolsAt j "kept" then
    let stale ← (← j.getObjVal? "stale").getBool?
    if stale ≠ detectGrantMutation kept then throw s!"{line}: model grant differs"
    return s!"grant {kept} {if stale then "stale" else "standing"}"
  if let .ok [child, parent] := boolsAt j "ownership" then
    let kept ← (← j.getObjVal? "kept_edge").getBool?
    if kept ≠ keepOwnership child parent then throw s!"{line}: model ownership differs"
    return s!"ownership {child} {parent}"
  if let .ok [before, after, equal] := boolsAt j "footprint" then
    let delta ← (← j.getObjVal? "delta").getStr?
    let model := match computeDelta before after equal with
      | .unchanged => "Unchanged"
      | .inserted => "Inserted"
      | .removed => "Removed"
      | .replaced => "Replaced"
    if delta ≠ model then throw s!"{line}: model footprint differs"
    return s!"footprint {before} {after} {equal}"
  let verdict ← (← j.getObjVal? "verdict").getStr?
  let model := custodyName (← custodyModel j)
  if verdict ≠ model then throw s!"{line}: model {model}"
  return s!"custody {line} {verdict}"

def checkGates (path : String) : IO (Except String Nat) := do
  let lines := (← IO.FS.lines path).toList.filter (· ≠ "")
  let mut answers : List String := []
  for line in lines do
    match checkGate line with
    | .ok answer => answers := answer :: answers
    | .error why => return .error why
  if answers.eraseDups.length ≠ 31 + 31 + 36 + 2 + 4 + 4 + 4 + 4 + 4 + 8 then
    return .error "gate trace omits a reach, grant, custody, ownership or footprint case"
  let words := ["within", "insufficient", "stale", "standing", "admitted",
    "program_version_mismatch", "external_dispatch_unsettled", "external_effect_cannot_rewind",
    "obligation_unsettled", "aftermath_unsettled", "aftermath_cannot_rewind"]
  match words.find? fun word => !answers.any (·.endsWith s!" {word}") with
  | none => return .ok answers.length
  | some missing => return .error s!"gate trace omits {missing}"

def checkArchiveAdmission (line : String) : Except String (Bool × Bool × Bool) := do
  let j ← Json.parse line
  let flag := fun name => (j.getObjVal? name).bind Json.getBool?
  let packet ← flag "digest"
  let epoch ← flag "epoch"
  let archive ← flag "archive"
  let decision ← flag "admitted"
  if decision ≠ SemanticGit.ArchiveReadmissionSoundness.verify packet epoch archive then
    throw s!"{line}: archive verification differs from its model"
  return (packet, epoch, archive)

def checkArchiveTrace (path : String) : IO (Except String Nat) := do
  let lines := (← IO.FS.lines path).toList.filter (· ≠ "")
  return do
    let cases ← lines.mapM checkArchiveAdmission
    if cases.eraseDups.length ≠ 8 then throw "archive trace omits a gate input"
    return cases.length

def checkArchiveAuditTrace (path : String) : IO (Except String Nat) := do
  let lines := (← IO.FS.lines path).toList.filter (· ≠ "")
  return do
    let cases ← lines.mapM fun line => do
      let j ← Json.parse line
      let flag := fun name => (j.getObjVal? name).bind Json.getBool?
      let valid ← flag "valid"
      let principal ← flag "principal"
      let revision ← flag "revision"
      let bound ← flag "bound"
      if bound ≠ SemanticGit.ArchiveReadmissionSoundness.bindAudit valid principal revision then
        throw s!"{line}: audit binding differs from its model"
      return (valid, principal, revision)
    if cases.eraseDups.length ≠ 8 then throw "audit trace omits a binding input"
    return cases.length

def main (args : List String) : IO UInt32 := do
  if let "impact-preview" :: paths := args then
    match ← SemanticGit.Conformance.ImpactPreview.check paths with
    | .error why => IO.eprintln s!"REFUTED: {why}"; return 1
    | .ok count => IO.println s!"conformance OK: {count} naming and workflow impact previews"; return 0
  if let ["settled-upstream", dir] := args then
    match ← SemanticGit.Conformance.SettledUpstream.check dir with
    | .error why => IO.eprintln s!"REFUTED: {why}"; return 1
    | .ok () => IO.println "conformance OK: six chained settlements on both media"; return 0
  if let ["settlement-producer-dispatch", dir] := args then
    match ← SemanticGit.Conformance.AtomicDerivedSettlement.checkProducerDispatch dir with
    | .error why => IO.eprintln s!"REFUTED: {why}"; return 1
    | .ok () => IO.println "conformance OK: settlement producer dispatch"; return 0
  if let ["atomic-settlement", dir] := args then
    match ← SemanticGit.Conformance.AtomicDerivedSettlement.check dir with
    | .error why => IO.eprintln s!"REFUTED: {why}"; return 1
    | .ok () => IO.println "conformance OK: Memory and Directory atomic settlement"; return 0
  if let ["managed-index-settlement", dir] := args then
    match ← SemanticGit.Conformance.AtomicDerivedSettlement.checkManaged dir with
    | .error why => IO.eprintln s!"REFUTED: {why}"; return 1
    | .ok () => IO.println "conformance OK: managed index reads and settlement refusal"; return 0
  if let ["workspace-undo", path] := args then
    let contents ← IO.FS.readFile path
    match (Json.parse contents).bind SemanticGit.Conformance.WorkspaceUndo.check with
    | .error why => IO.eprintln s!"REFUTED: {why}"; return 1
    | .ok count => IO.println s!"conformance OK: {count} workspace movements"; return 0
  if let ["--structural-footprint", root] := args then
    match ← SemanticGit.Conformance.StructuralFootprint.check root with
    | .error why => IO.eprintln s!"REFUTED: {why}"; return 1
    | .ok () => IO.println "conformance OK: Memory and Directory ownership and footprint transitions"; return 0
  if let ["--gates", gatePath] := args then
    match ← checkGates gatePath with
    | .error why => IO.eprintln s!"REFUTED: {why}"; return 1
    | .ok count => IO.println s!"conformance OK: {count} gate answers"; return 0
  if let ["archive-readmission", path] := args then
    match ← checkArchiveTrace path with
    | .error why => IO.eprintln s!"REFUTED: {why}"; return 1
    | .ok count => IO.println s!"conformance OK: {count} archive admission cases"; return 0
  if let ["custody", dir] := args then
    match ← SemanticGit.Conformance.Custody.check dir with
    | .error why => IO.eprintln s!"REFUTED: {why}"; return 1
    | .ok count => IO.println s!"conformance OK: {count} merge occurrence, review session and promotion key histories"; return 0
  if let ["references", dir] := args then
    match ← SemanticGit.Conformance.References.check dir with
    | .error why => IO.eprintln s!"REFUTED: {why}"; return 1
    | .ok count => IO.println s!"conformance OK: {count} protection, root adoption and retained parent answers"; return 0
  if let ["environments", dir] := args then
    match ← SemanticGit.Conformance.Environments.check dir with
    | .error why => IO.eprintln s!"REFUTED: {why}"; return 1
    | .ok count => IO.println s!"conformance OK: {count} dry-run reopenings and fork ceiling decisions"; return 0
  if let ["archive-audit", path] := args then
    match ← checkArchiveAuditTrace path with
    | .error why => IO.eprintln s!"REFUTED: {why}"; return 1
    | .ok count => IO.println s!"conformance OK: {count} audit binding cases"; return 0
  let [path, asOfPath, forkPath, basePath, mergePath, patchPath, edgePath, workflowPath,
      gatePath, namingPath, namingReplayPath] := args
    | IO.eprintln "usage: conformance <receipt_parents.ndjson> <as_of_time.ndjson> <fork_isolation.ndjson> <merge_base.ndjson> <merge_algebra.ndjson> <patches.ndjson> <parent_edges.ndjson> <workflows.ndjson> <gates.ndjson> <naming.ndjson> <naming_replay.ndjson>"
      return 2
  match ← SemanticGit.Conformance.Naming.checkNamingReplay namingReplayPath with
  | .error why => IO.eprintln s!"REFUTED: {why}"; return 1
  | .ok count => IO.println s!"conformance OK: {count} rebuilt lineage rows"
  match ← SemanticGit.Conformance.Naming.checkNaming namingPath with
  | .error why => IO.eprintln s!"REFUTED: {why}"; return 1
  | .ok count => IO.println s!"conformance OK: {count} naming verdicts"
  let lines := (← IO.FS.lines path).toList.filter (· ≠ "")
  let mut calls : List (String × List Nat) := []
  for line in lines do
    match checkLine line with
    | .ok call => calls := call :: calls
    | .error why => IO.eprintln s!"REFUTED: {why}"; return 1
  let covered := ["from_ordered", "decode", "merge"].all (fun door => calls.any (·.1 = door))
    && calls.contains ("from_world_parents", [1, 1])
    && calls.contains ("from_world_parents", [1, 2])
  if !covered then
    IO.eprintln "REFUTED: trace omits a door"; return 1
  match ← checkPatches patchPath, ← checkEdges edgePath, ← checkWorkflows workflowPath,
    ← checkGates gatePath with
  | .error why, _, _, _ | _, .error why, _, _ | _, _, .error why, _ | _, _, _, .error why =>
    IO.eprintln s!"REFUTED: {why}"; return 1
  | .ok patches, .ok edges, .ok workflows, .ok gates =>
    IO.println s!"conformance OK: {patches} patch and disclosure answers, {edges} parent edges, {workflows} workflow and causal merge answers, {gates} reach, grant and custody answers"
  match ← checkAsOf asOfPath, ← checkForks forkPath, ← checkHistories basePath,
    ← checkMerges mergePath with
  | .error why, _, _, _ | _, .error why, _, _ | _, _, .error why, _ | _, _, _, .error why =>
    IO.eprintln s!"REFUTED: {why}"; return 1
  | .ok answered, .ok isolated, .ok bases, .ok merges =>
    IO.println s!"conformance OK: {lines.length} calls, {answered} as-of answers, {isolated} isolation answers, {bases} merge base answers, {merges} merge outcomes"
    return 0
