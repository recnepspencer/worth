import SemanticGit.Conformance.Custody

/-! The reference traces of worth-court-runtime-world: every protection verdict
at a moving or ending reference (`protection_trace`), every adoption of the
serving root (`root_adoption_trace`), and what compaction keeps of ended
branches (`retained_parents_trace`). -/
namespace SemanticGit.Conformance.References

open Lean SemanticGit.Conformance.Custody

open SemanticGit.ReferenceCell in
def kindNamed : String → Except String MoveKind
  | "write" => pure .write
  | "merge" => pure .merge
  | "fast_forward" => pure .fastForward
  | "retire" => pure .retire
  | "administer" => pure .administer
  | "navigate" => pure .navigate
  | other => throw s!"unknown move kind {other}"

open SemanticGit.ReferenceCell in
def verdictWord : Except Denial Unit → String
  | .ok () => "admitted"
  | .error .immutableTag => "immutable_tag"
  | .error .directWriteForbidden => "direct_write_forbidden"
  | .error .deleteForbidden => "delete_forbidden"
  | .error .mergeAbilityRequired => "merge_ability_required"
  | .error .boundReviewRequired => "bound_review_required"
  | .error .distinctApproverRequired => "distinct_approver_required"
  | .error .administerAbilityRequired => "administer_ability_required"
  | .error .navigationForbidden => "navigation_forbidden"
  | .error .permitMismatch => "permit_mismatch"
  | .error .staleProtectionEpoch => "stale_protection_epoch"
  | .error .staleAuthority => "stale_authority"

open SemanticGit.ReferenceCell in
/-- One verdict against `verifyMovePermit`. The reference is protected once
(epoch 1); a stale-epoch decision was made at 1 and judged at 2. -/
def checkProtection (line : String) : Except String String := do
  let j ← Json.parse line
  let rules := Rules.ofBits (← (← j.getObjVal? "rules").getNat?)
  let kind ← kindNamed (← (← j.getObjVal? "kind").getStr?)
  let abilities := Abilities.ofBits (← (← j.getObjVal? "abilities").getNat?)
  let result ← (← j.getObjVal? "result").getStr?
  let current : Nat → Option Nat := fun authority => if authority = 0 then some 7 else none
  let decided (reference epoch : Nat) : Option Decision :=
    some ⟨⟨reference, 0, kind, epoch, 0, 7⟩, abilities⟩
  let moved (epoch : Nat) : Moved := ⟨1, 0, rules, epoch, false⟩
  let model ← match ← (← j.getObjVal? "scope").getStr? with
    | "current" => pure (verifyMovePermit (moved 1) kind (decided 1 1) current)
    | "other_reference" => pure (verifyMovePermit (moved 1) kind (decided 2 1) current)
    | "stale_authority" => pure (verifyMovePermit (moved 1) kind (decided 1 1) fun _ => some 8)
    | "stale_epoch" => pure (verifyMovePermit (moved 2) kind (decided 1 1) current)
    | "none" => pure (verifyMovePermit (moved 1) kind none current)
    | other => throw s!"unknown decision scope {other}"
  if result ≠ verdictWord model then throw s!"{line}: model {verdictWord model}"
  return result

open SemanticGit.WorkspaceRefPreserved in
def adoptionWord : Except Denial Home → String
  | .ok _ => "adopted"
  | .error .rootReplaced => "root_replaced"
  | .error .candidateSourceMismatch => "candidate_source_mismatch"
  | .error (.custody _) => "custody"

open SemanticGit.WorkspaceRefPreserved in
/-- One adoption against `Home.adopt`, over the first-parent edges it read:
branch `0` holds the expected head and branch `1` the candidate's. -/
def checkAdoption (line : String) : Except String String := do
  let j ← Json.parse line
  let edges ← natPairs j "edges"
  let expectedHead ← (← j.getObjVal? "expected_head").getNat?
  let candidateHead ← (← j.getObjVal? "candidate_head").getNat?
  let current ← (← j.getObjVal? "root_is_expected").getBool?
  let forked ← (← j.getObjVal? "fork").getBool?
  let home : Home := ⟨if current then 0 else 9,
    fun branch => if branch = 0 then expectedHead else candidateHead,
    fun commit => (edges.find? (·.1 = commit)).map Prod.snd,
    fun candidate expected => forked && candidate = 1 && expected = 0⟩
  let model := adoptionWord (home.adopt 64 0 1)
  let result ← (← j.getObjVal? "result").getStr?
  if result ≠ model then throw s!"{line}: model {model}"
  if result = "adopted" && !(← (← j.getObjVal? "replaced_head_kept").getBool?) then
    throw s!"{line}: the replaced branch lost its head"
  return result

open SemanticGit.NoDanglingParent in
/-- One ended branch against the catalog model: the fork chain over the root,
the root's next head, the merge when there is one; the branch head released,
then every fork commit offered to folding and reclamation, oldest first. -/
def checkRetained (line : String) : Except String Bool := do
  let j ← Json.parse line
  let merged ← (← j.getObjVal? "merged").getBool?
  let fork ← ids j "fork"
  let retained ← ids j "retained"
  let (tip, mainline, mergeCommit) := (fork.getLast?.getD 0, 1000, 1001)
  let chain := (fork.zip (0 :: fork)).map fun (commit, parent) => Op.install commit (some parent) none
  let merge := if merged then [Op.install mergeCommit (some mainline) (some tip), .protect mergeCommit]
    else []
  let compaction := (List.range fork.length).flatMap fun _ =>
    fork.flatMap fun commit => [Op.fold commit, .reclaim commit]
  let ops := [Op.install 0 none none, .protect 0] ++ chain ++
    [.protect tip, .install mainline (some 0) none, .protect mainline] ++ merge ++
    [.release tip] ++ compaction
  let catalog := ops.foldl Catalog.step Catalog.empty
  let model := fork.filter catalog.installed.contains
  if retained ≠ model then throw s!"{line}: model retains {model}"
  return merged && !retained.isEmpty

/-- The three reference traces in `dir`. Every protection verdict, every
adoption verdict, and a kept as well as a reclaimed head must appear. -/
def check (dir : String) : IO (Except String Nat) := do
  let protection ← nonEmptyLines s!"{dir}/protection.ndjson"
  let adoptions ← nonEmptyLines s!"{dir}/root_adoption.ndjson"
  let retained ← nonEmptyLines s!"{dir}/retained_parents.ndjson"
  return do
    let verdicts ← protection.mapM checkProtection
    for word in ["admitted", "direct_write_forbidden", "delete_forbidden",
        "merge_ability_required", "bound_review_required", "distinct_approver_required",
        "administer_ability_required",
        "permit_mismatch", "stale_protection_epoch", "stale_authority"] do
      if !verdicts.contains word then throw s!"no protection verdict was {word}"
    let adopted ← adoptions.mapM checkAdoption
    for word in ["adopted", "root_replaced", "candidate_source_mismatch"] do
      if !adopted.contains word then throw s!"no adoption was {word}"
    let kept ← retained.mapM checkRetained
    if !kept.any id || kept.all id then throw "retained trace lacks a kept or a reclaimed head"
    return protection.length + adoptions.length + retained.length

end SemanticGit.Conformance.References
