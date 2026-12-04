import Lean.Data.Json
import ReachabilityClosure.Executable

/-!
# Executable Rust ↔ model conformance

Reads the NDJSON trace the closure kernel's differential test writes (one
line per single edge transition: the closure graph's edges before it, the
operation, and the closure before and after, each pair with its distance)
and checks every line against the proved transition functions:

* the closure before the step is the reachability closure of its edges
  (the precondition `Represents` of both closure theorems);
* an insertion's closure after is exactly `insertStep` of the closure before
  (`insertStep_closure`);
* a deletion's closure after is exactly `deleteStep` of the closure before,
  and the re-derivation iterate is settled (`deleteStep_closure`);
* every stored distance is the breadth-first shortest distance in the graph
  after the step (a computational cross-check; distances are not part of
  the closure theorems).

Exits 0 iff every line refines the model. A checker, not a model: it
carries no `proof-mirror:` pin.
-/
open Lean ReachabilityClosure

abbrev Pair := Nat × Nat

structure Step where
  index : Nat
  op : String
  u : Nat
  v : Nat
  edges : List Pair
  before : List (Nat × Nat × Nat)
  after : List (Nat × Nat × Nat)
  /-- A `settle` line: the declared capacity and whether the stored state is
  over budget. -/
  maxDepth : Nat := 0
  maxPairs : Nat := 0
  over : Bool := false

def pair (j : Json) : Except String Pair := do
  match (← j.getArr?).toList with
  | [a, b] => pure (← a.getNat?, ← b.getNat?)
  | _ => throw s!"edge is not [source, target]: {j.compress}"

def entry (j : Json) : Except String (Nat × Nat × Nat) := do
  match (← j.getArr?).toList with
  | [a, b, d] => pure (← a.getNat?, ← b.getNat?, ← d.getNat?)
  | _ => throw s!"pair is not [from, to, distance]: {j.compress}"

def parseStep (line : String) : Except String Step := do
  let j ← Json.parse line
  pure {
    index := ← (← j.getObjVal? "step").getNat?
    op := ← (← j.getObjVal? "op").getStr?
    u := ← (← j.getObjVal? "u").getNat?
    v := ← (← j.getObjVal? "v").getNat?
    edges := ← (← (← j.getObjVal? "edges").getArr?).toList.mapM pair
    before := ← (← (← j.getObjVal? "before").getArr?).toList.mapM entry
    after := ← (← (← j.getObjVal? "after").getArr?).toList.mapM entry
    maxDepth := (j.getObjValAs? Nat "max_depth").toOption.getD 0
    maxPairs := (j.getObjValAs? Nat "max_pairs").toOption.getD 0
    over := (j.getObjValAs? Bool "over").toOption.getD false }

def pairsOf (l : List (Nat × Nat × Nat)) : List Pair := l.map fun (x, y, _) => (x, y)

def sameSet (a b : List Pair) : Bool := a.all (b.contains ·) && b.all (a.contains ·)

/-- Breadth-first shortest distances from `x` (one or more steps). -/
partial def distancesFrom (edges : List Pair) (x : Nat) : List (Nat × Nat) :=
  let rec go (frontier : List Nat) (depth : Nat) (seen : List (Nat × Nat)) : List (Nat × Nat) :=
    let next := (frontier.flatMap fun a => (edges.filter (·.1 == a)).map (·.2)).eraseDups
    let fresh := next.filter fun b => !(seen.any (·.1 == b))
    if fresh.isEmpty then seen
    else go fresh (depth + 1) (seen ++ fresh.map (·, depth + 1))
  go [x] 0 []

def closureOf (edges : List Pair) : List (Nat × Nat × Nat) :=
  let vertices := (edges.flatMap fun (a, b) => [a, b]).eraseDups
  vertices.flatMap fun x => (distancesFrom edges x).map fun (y, d) => (x, y, d)

def sameEntries (a b : List (Nat × Nat × Nat)) : Bool :=
  a.all (b.contains ·) && b.all (a.contains ·)

/-- A commit's settle (`OverBudget.lean`): exact iff the full closure of the
final edges fits the declared capacity, holding exactly that closure;
otherwise over budget, holding no pair. -/
def checkSettle (s : Step) : Except String Unit := do
  let full := closureOf s.edges
  let fits := full.length ≤ s.maxPairs && full.all fun (_, _, d) => d ≤ s.maxDepth
  if fits then
    unless !s.over && sameEntries s.after full do
      throw s!"step {s.index}: a graph within capacity must settle exact with its closure"
  else
    unless s.over && s.after.isEmpty do
      throw s!"step {s.index}: a graph past capacity must settle over budget with no pairs"

def check (s : Step) : Except String Unit := do
  if s.op == "settle" then
    return ← checkSettle s
  let C := pairsOf s.before
  unless sameEntries s.before (closureOf s.edges) do
    throw s!"step {s.index}: the closure before is not the closure of its edges"
  let (expected, after) ← match s.op with
    | "insert" =>
      pure (insertStep C s.u s.v, s.edges ++ [(s.u, s.v)])
    | "delete" =>
      let remaining := s.edges.filter (· != (s.u, s.v))
      let fuel := (candidates C s.u s.v).length + 1
      unless settled remaining C s.u s.v fuel do
        throw s!"step {s.index}: the re-derivation did not settle"
      pure (deleteStep remaining C s.u s.v fuel, remaining)
    | other => throw s!"step {s.index}: unknown operation {other}"
  unless sameSet (pairsOf s.after) expected do
    throw s!"step {s.index}: the {s.op} of ({s.u}, {s.v}) disagrees with the model"
  unless sameEntries s.after (closureOf after) do
    throw s!"step {s.index}: a stored distance is not the shortest distance"

def main (args : List String) : IO UInt32 := do
  let [path] := args | do
    IO.eprintln "usage: conformance <trace.ndjson>"
    return 2
  let lines := (← IO.FS.lines path).toList.filter (!·.isEmpty)
  let mut inserts := 0
  let mut deletes := 0
  let mut settles := 0
  let mut over := 0
  for line in lines do
    match parseStep line >>= fun s => (check s).map fun () => s with
    | .error message =>
      IO.eprintln message
      return 1
    | .ok s =>
      if s.op == "insert" then inserts := inserts + 1
      else if s.op == "delete" then deletes := deletes + 1
      else
        settles := settles + 1
        if s.over then over := over + 1
  if inserts == 0 || deletes == 0 then
    IO.eprintln s!"trace exercises too little: {inserts} inserts, {deletes} deletes"
    return 1
  IO.println s!"conformance: {lines.length} transitions refine the model ({inserts} inserts, {deletes} deletes, {settles} settles of which {over} over budget)"
  return 0
