-- proof-mirror: crates/worth-relational-publication/src/authority/commit/preparation/input_residency.rs:71-90 sha256:75201057940db6817a6b721f5652b9639f925a9eb0f2d4926ff85cc6282dc533
-- proof-mirror: crates/worth-relational-durability/src/storage/residency/region_load/layered/page_edit.rs:98-105 sha256:25fa23aad448065848b0a7c2e994e3a9fa4a1c3c834d9fa50f158e3e3358611a
-- proof-mirror: crates/worth-relational-storage/src/storage/residency/region_image/history_incidence.rs:69-121 sha256:ce69906334930a22490fe5d399b8d9be95e58017a32ee638abd54ab51c555e15
-- proof-mirror: crates/worth-relational-durability/src/storage/residency/region_load/layered/chunk_recipe.rs:103-109 sha256:91fffa6743368eb2b8cab5cf6bc4d29d7b663bd9642f0efcd83a6f972cc6ff20
-- proof-mirror: crates/worth-relational-branch/src/visibility/materialization/read_records/projection/residency.rs:19-57 sha256:fcd0df4285e09452b7db7e1da85aeebe05b1d1ae2aa2c7ad342b0f87e262d482

import Lean

namespace SparseRelationPages

structure Relation where
  source : Nat
  target : Nat
  label : Nat
  deriving DecidableEq, Repr

inductive Direction where
  | outgoing
  | incoming
  deriving DecidableEq

abbrev Rows := Nat → Option Relation
abbrev Membership := Direction → Nat → Nat → Bool

def endpoint (direction : Direction) (row : Relation) : Nat :=
  match direction with
  | .outgoing => row.source
  | .incoming => row.target

def incidence (row : Option Relation) (direction : Direction) (entity : Nat) : Bool :=
  match row with
  | none => false
  | some row => endpoint direction row == entity

def scan (rows : Rows) : Membership :=
  fun direction entity key => incidence (rows key) direction entity

def replace (rows : Rows) (edited : Nat) (row : Option Relation) : Rows :=
  fun key => if key = edited then row else rows key

-- A journal changes the two endpoint buckets reached by the old or new row.
def reseal (before : Rows) (buckets : Membership) (edited : Nat) (row : Option Relation) :
    Membership :=
  fun direction entity key =>
    if key = edited &&
        (incidence (before edited) direction entity || incidence row direction entity) then
      incidence row direction entity
    else buckets direction entity key

theorem reseal_eq_scan (before : Rows) (buckets : Membership) (edited : Nat)
    (row : Option Relation) (consistent : buckets = scan before) :
    reseal before buckets edited row = scan (replace before edited row) := by
  subst buckets
  funext direction entity key
  by_cases same : key = edited
  · subst key
    cases old : incidence (before edited) direction entity <;>
      cases next : incidence row direction entity <;>
      simp [reseal, scan, replace, old, next]
  · simp [reseal, scan, replace, same]

-- One row replacement can require at most two endpoint buckets in each direction.
def endpointWrites (before after : Option Relation) (direction : Direction) : List Nat :=
  (before.map (endpoint direction)).toList ++ (after.map (endpoint direction)).toList

theorem one_relation_has_at_most_four_endpoint_writes (before after : Option Relation) :
    (endpointWrites before after .outgoing).length +
      (endpointWrites before after .incoming).length ≤ 4 := by
  cases before <;> cases after <;> simp [endpointWrites]

structure Pages where
  rows : Rows
  buckets : Membership

def write (pages : Pages) (edited : Nat) (row : Option Relation) : Pages :=
  ⟨replace pages.rows edited row, reseal pages.rows pages.buckets edited row⟩

-- Reopen reads the sealed pages at their original addresses.
def readRow (pages : Pages) (key : Nat) : Option Relation := pages.rows key

def readEndpoint (pages : Pages) (direction : Direction) (entity key : Nat) : Bool :=
  pages.buckets direction entity key

theorem reopen_sequence (initial : Pages) (edits : List (Nat × Option Relation))
    (consistent : initial.buckets = scan initial.rows) :
    let reopened := edits.foldl (fun pages (key, row) => write pages key row) initial
    let hydrated := edits.foldl (fun rows (key, row) => replace rows key row) initial.rows
    (∀ key, readRow reopened key = hydrated key) ∧
    (∀ direction entity key,
      readEndpoint reopened direction entity key = scan hydrated direction entity key) := by
  induction edits generalizing initial with
  | nil => exact ⟨fun _ => rfl, fun _ _ _ => congrFun (congrFun (congrFun consistent _) _) _⟩
  | cons edit tail ih =>
    exact ih (write initial edit.1 edit.2)
      (reseal_eq_scan initial.rows initial.buckets edit.1 edit.2 consistent)

-- Preserving the outgoing bucket at retirement leaves a stale incidence.
def keepOutgoingOnDelete (before : Rows) (buckets : Membership) (edited : Nat)
    (row : Option Relation) : Membership :=
  fun direction entity key =>
    if direction = .outgoing && row.isNone then buckets direction entity key
    else reseal before buckets edited row direction entity key

theorem outgoing_delete_mutant_diverges :
    let rows : Rows := fun key => if key = 6 then some ⟨3, 14, 8⟩ else none
    keepOutgoingOnDelete rows (scan rows) 6 none .outgoing 3 6 ≠
      scan (replace rows 6 none) .outgoing 3 6 := by decide

end SparseRelationPages

namespace SparseRelationPages

structure TraceStep where
  operation : String
  relation : Nat
  source : Nat
  target : Nat
  input : Nat
  row : Int
  outgoing : Bool
  incoming : Bool
  deriving Lean.FromJson

def step (pages : Pages) (event : TraceStep) : Except String Pages := do
  let old := readRow pages event.relation
  let reopened ← match event.operation, old with
    | "insert", none => pure (write pages event.relation (some ⟨event.source, event.target, event.input⟩))
    | "update", some row => pure (write pages event.relation (some { row with label := event.input }))
    | "delete", some _ => pure (write pages event.relation none)
    | "reopen", _ => pure pages
    | _, _ => throw s!"invalid {event.operation} of relation {event.relation}"
  let label := (readRow reopened event.relation).elim (-1) (fun row => Int.ofNat row.label)
  unless label == event.row &&
      readEndpoint reopened .outgoing event.source event.relation == event.outgoing &&
      readEndpoint reopened .incoming event.target event.relation == event.incoming do
    throw s!"different row or incidence after {event.operation} of relation {event.relation}"
  pure reopened

def replay (json : Lean.Json) : Except String Nat := do
  let states ← (← json.getObjVal? "states").getArr?
  let mut pages : Pages := ⟨fun _ => none, fun _ _ _ => false⟩
  for state in states.toList.drop 1 do
    let event : TraceStep ← Lean.fromJson? state
    pages ← step pages event
  pure (states.size - 1)

end SparseRelationPages

def main (args : List String) : IO Unit := do
  let [path] := args | throw (IO.userError "Expected one ITF path")
  let parsed := (Lean.Json.parse (← IO.FS.readFile path)).bind SparseRelationPages.replay
  match parsed with
  | .ok count => IO.println s!"Checked {count} Directory transitions"
  | .error cause => throw (IO.userError cause)
