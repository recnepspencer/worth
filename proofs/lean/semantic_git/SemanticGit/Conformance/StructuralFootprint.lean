import SemanticGit.Conformance.History

/-! Observations at the hosted merge, directed patch and managed-watch doors. -/
namespace SemanticGit.Conformance.StructuralFootprint

open Lean SemanticGit.StructuralFootprintSoundness

private def pairs (j : Json) (key : String) : Except String (List (Nat × Nat)) := do
  (← (← j.getObjVal? key).getArr?).toList.mapM fun row => do
    let [a, b] := (← row.getArr?).toList | throw s!"invalid {key} pair"
    return (← a.getNat?, ← b.getNat?)

private def checkOwnership (line : String) : Except String Unit := do
  let j ← Json.parse line
  let removed ← pairs j "removed"
  let restored ← pairs j "restored"
  let edges ← pairs j "edges"
  let ranks := fun (rows : List (Nat × Nat)) => (rows.map Prod.snd).mergeSort (· ≤ ·)
  if ranks removed != [0, 1, 2] || ranks restored != [0, 1, 2] then
    throw "the cascade and Restore must each have the three structural kinds"
  let retired := removed.map Prod.fst
  let live := restored.map Prod.fst
  if (retired ++ live).eraseDups.length != 6 then
    throw "Restore must allocate fresh identities for the whole subtree"
  for (child, parent) in edges do
    if !keepOwnership (live.contains child) (live.contains parent) then
      throw "a restored edge references a retired or missing identity"
  for (record, rank) in restored do
    let owners := (edges.filter (fun edge => edge.1 == record)).map Prod.snd
    let parent := (restored.find? fun row => row.2 + 1 == rank).map Prod.fst
    if owners != parent.toList then
      throw "a live structural child must have exactly one owner of the declared rank"

private structure Cell where
  id : Nat
  title : String
  start : Int
  stop : Int
  deriving DecidableEq

private def cells (j : Json) (key : String) : Except String (List Cell) := do
  (← (← j.getObjVal? key).getArr?).toList.mapM fun row => do
    let [id, title, start, stop] := (← row.getArr?).toList | throw "invalid scan cell"
    return ⟨← id.getNat?, ← title.getStr?, ← start.getInt?, ← stop.getInt?⟩

private def checkFootprint (line : String) : Except String Unit := do
  let j ← Json.parse line
  let before ← cells j "before"
  let after ← cells j "after"
  let keys := (before.map Cell.id ++ after.map Cell.id).eraseDups
  if keys.length != 2 || before.length != 2 || after.length != 2 then
    throw "expected two uniquely keyed cells in each complete scan"
  let lookup := fun (rows : List Cell) (id : Nat) => rows.find? (·.id == id)
  let transitions := keys.map (fun id => (lookup before id, lookup after id))
  let patched := (transitions.map (fun (prior, next) =>
    applyDelta (cellDelta prior next) prior next)).filterMap id
  let titles := fun (rows : List Cell) =>
    (rows.filter (fun cell => cell.title.toLower.startsWith "al")).map Cell.id
  let focus := fun (rows : List Cell) =>
    (rows.filter (fun cell => cell.start < 30 && cell.stop > 22)).map Cell.id
  if titles before == titles after || focus before == focus after then
    throw "the two-parent merge must change both watched result sets"
  if (← ids j "titles") != titles patched || (← ids j "focus") != focus patched then
    throw "delivered watch rows disagree with incremental evaluation of the authored footprint"

private def checkClear (line : String) : Except String Unit := do
  let j ← Json.parse line
  let read := fun key => do
    match ← j.getObjVal? key with
    | .null => pure none
    | value => pure (some (← value.getInt?))
  let before ← read "before"
  let after ← read "after"
  let delivered ← read "delivered"
  let delta := cellDelta before after
  if delta != .removed || applyDelta delta before after != delivered then
    throw "the source's optional-field removal must reach the retained spatial watch"

def check (root : String) : IO (Except String Unit) := do
  for medium in ["memory", "directory"] do
    let structural ← IO.FS.readFile s!"{root}/structural_restore_{medium}.ndjson"
    let footprint ← IO.FS.readFile s!"{root}/merge_footprint_{medium}.ndjson"
    let clear ← IO.FS.readFile s!"{root}/merge_optional_clear_{medium}.ndjson"
    match checkOwnership structural, checkFootprint footprint, checkClear clear with
    | .error why, _, _ | _, .error why, _ | _, _, .error why => return .error s!"{medium}: {why}"
    | .ok (), .ok (), .ok () => pure ()
  return .ok ()

end SemanticGit.Conformance.StructuralFootprint
