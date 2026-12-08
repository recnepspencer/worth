import Lean.Data.Json
import SemanticGit.AtomicDerivedSettlement
import SemanticGit.CausalMergeSoundness

namespace SemanticGit.Conformance.AtomicDerivedSettlement

open Lean
open SemanticGit.AtomicDerivedSettlement

private def number (row : Json) (key : String) : Except String Nat :=
  (row.getObjVal? key).bind Json.getNat?

private def took (row : Json) : Except String String :=
  (row.getObjVal? "took").bind Json.getStr?

private def observation (p : Publication) (row : Json) : Except String Unit := do
  let count ← number row "commits"
  let width ← number row "width"
  let depth ← number row "depth"
  let area ← number row "area"
  if head 0 (some p) ≠ count || p.commit.authored ≠ [width, depth] ||
      p.commit.derived ≠ [area] then
    throw "published head or rows differ from the single occurrence"

private def replay (trace : Json) (durable : Bool) : Except String Unit := do
  let rows ← (← trace.getObjVal? "states").getArr?
  let init :: prepared :: merged :: tail := rows.toList | throw "missing settlement steps"
  if (← took init) ≠ "Init" || (← took prepared) ≠ "PrepareMerge" ||
      (← took merged) ≠ "MergeReturned" || (← number prepared "commits") ≠ head 0 none then
    throw "expected a prepared candidate followed by one merge return"
  let width ← number prepared "width"
  let depth ← number prepared "depth"
  let some pending := attempt 0 [width, depth] (some [width * depth])
    | throw "settlement preparation refused"
  let completed := wake (release (resume pending))
  observation completed merged
  match durable, tail with
  | false, [] => pure ()
  | true, [reopened] =>
    if (← took reopened) ≠ "Reopen" then throw "missing Directory reopen"
    observation (resume completed) reopened
  | _, _ => throw "unexpected steps after merge"

def check (dir : System.FilePath) : IO (Except String Unit) := do
  let memory ← IO.FS.readFile (dir / "atomic_settlement_memory.itf.json")
  let directory ← IO.FS.readFile (dir / "atomic_settlement_directory.itf.json")
  return do
    replay (← Json.parse memory) false
    replay (← Json.parse directory) true

private def hits (row : Json) : Except String (List Nat) := do
  let values ← (← row.getObjVal? "hits").getArr?
  values.toList.mapM Json.getNat?

private def replayManaged (trace : Json) : Except String Unit := do
  let rows ← (← trace.getObjVal? "states").getArr?
  let [init, read, returned] := rows.toList | throw "expected one decision and its returned head"
  if (← took init) ≠ "Init" || (← took read) ≠ "Read" || (← took returned) ≠ "Return" then
    throw "unexpected managed settlement steps"
  let basis ← (read.getObjVal? "basis").bind Json.getStr?
  let selected : SemanticGit.CausalMergeSoundness.ManagedReadBasis ←
    match basis with
    | "authored" => pure .authored
    | "parent" => pure .settledParent
    | _ => throw "unadmitted managed read basis"
  let beforeDepth ← number read "beforeDepth"
  let beforeOutput ← number read "beforeOutput"
  let candidate ← number read "candidateDepth"
  let width ← number read "beforeWidth"
  let probe ← number read "probe"
  let some expected := spatialProbe selected true [beforeOutput] [candidate] (· == probe)
    | throw "model refused the managed read"
  if (← hits read) ≠ expected || (← hits returned) ≠ expected ||
      (← number read "commits") ≠ 0 || (← number read "headDepth") ≠ beforeDepth ||
      (← number read "headOutput") ≠ beforeOutput then
    throw "the observed probe or its input head differs from the model"
  let allowed ← (read.getObjVal? "allowed").bind Json.getBool?
  let published := attempt 0 [width, candidate] (if allowed then some [width * candidate] else none)
  if (← number returned "commits") ≠ head 0 published ||
      (← number returned "headDepth") ≠ (if allowed then candidate else beforeDepth) ||
      (← number returned "headOutput") ≠ (if allowed then width * candidate else beforeOutput) then
    throw "the returned head differs from the model"

def checkManaged (dir : System.FilePath) : IO (Except String Unit) := do
  for name in ["authored", "parent", "refusal"] do
    let trace ← IO.FS.readFile (dir / s!"managed_index_settlement_{name}.itf.json")
    if let .error cause := (Json.parse trace).bind replayManaged then
      return .error s!"{name}: {cause}"
  return .ok ()

open SemanticGit.CausalMergeSoundness in
/-- The Rust courts retain an output before the settlement in the first
three cases, and publish a fresh replacement before the later ordinary edit.
Model positions represent that order rather than medium-specific commit IDs. -/
def checkProducerDispatch (dir : System.FilePath) : IO (Except String Unit) := do
  let cases : List (String × SettlementRoute × Nat) :=
    [("remaining", .remaining, 1), ("recovery", .remaining, 1),
     ("lazy", .lazy, 1), ("later_edit", .lazy, 3)]
  let producers : List ProducerCase := [⟨[0], false, false, 0⟩, ⟨[0], true, true, 0⟩]
  for (name, route, origin) in cases do
    let row ← IO.FS.readFile (dir / s!"producer_dispatch_{name}.json")
    let observed := (Json.parse row).bind (·.getObjVal? "fresh") |>.bind Json.getBool?
    let selected := selectProducer producers 0 (needsFresh route (some 2) [some origin])
    match observed, selected with
    | .ok actual, some expected =>
      if actual ≠ expected.fresh then
        return .error s!"{name}: Rust producer differs from the model"
    | .error failure, _ => return .error failure
    | _, none => return .error s!"{name}: the model refused an installed case"
  return .ok ()

end SemanticGit.Conformance.AtomicDerivedSettlement
