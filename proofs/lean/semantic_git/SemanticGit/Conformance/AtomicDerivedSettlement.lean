import Lean.Data.Json
import SemanticGit.AtomicDerivedSettlement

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

end SemanticGit.Conformance.AtomicDerivedSettlement
