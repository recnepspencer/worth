/-!
# Post-Checkpoint Settlement Equivalence & Empty Footprint Binding Persistence

Proves that settling a commit after `checkpoint` + `reopen` over the unified
paged `BranchDerived` produces the exact same settled outputs, witness sets,
and principal disclosure views as warm settlement, and that persisting the
footprint declaration binding even when `layers` is empty yields `0` full-branch
directory scans after reopen.
-/

/- Assumptions & Code-Path Map
System guarantee: warm commit settlement and post-checkpoint-reopen commit
settlement produce identical settled outputs, witnesses, and disclosure views
for every principal, with zero directory scans on matching empty footprint
bindings.

Projection guarantee: projection_survives_hydration covers layout 8's ordered
stamp pair, read selector and seen stamp, at the field level. The codecs in
crates/worth-relational/src/derived/parts.rs (put_settled, get_settled) and
crates/worth-relational/src/derived/read_wire.rs (put_read, get_read) preserve
these fields. Graph::install_settled in crates/worth-signal/src/graph/hydrate.rs
restores the selector. The condition vector in
crates/worth-relational/tests/suite/producer_fences/scalar_cutoff.rs::condition_vector_survives_checkpoint_with_both_output_read_paths exercises
a split stamp across checkpoint. Mutants swap the stamps or lose the bit.
Page integrity and validation of unrelated columns are outside this lemma.

Assumptions:
  A1 `worth-signal` commits and walks the dirty cone through `EdgeStore`
     without distinguishing warm vs reopened heads
     (crates/worth-signal/src/graph/commit.rs `Marking`,
     crates/worth-signal/src/graph/storage.rs `EdgeStore`,
     `extend_cone_with_store`).
  A2 `put_heads` and `take_heads` round-trip each head's `BranchDerived`
     (`PartsTree`, `PagedEdgeStore`, and `FootprintWire`) into the exact same
     runtime representation used for warm commits
     (crates/worth-relational/src/derived/checkpoint.rs `put_heads`,
     `take_heads`, `HeadWire`,
     crates/worth-relational/src/derived/edge_store.rs `PagedEdgeStore`).
  A3 `FootprintIndex::wire` emits `Some(FootprintWire { binding, layers })`
     even when `layers` is empty, and `FootprintIndex::take` clears `rebuild`
     whenever the persisted binding matches the schema binding
     (crates/worth-relational/src/derived/wave/dag/index/wire.rs `FootprintIndex`,
     crates/worth-value/src/footprint/directory.rs `FootprintWire`).

Rust witnesses:
  courts/cad-graph-court/tests/suite/post_checkpoint_equivalence/lean_vector.rs::post_checkpoint_equivalence_matches_lean_vector
-/

namespace PostCheckpointEquivalence

abbrev TargetId := Nat
abbrev RowKey := Nat
abbrev RegionId := Nat
abbrev Principal := Nat
abbrev Binding := Nat

/-- One settled derived output with its witness list (scopes/owners that must
    all be readable by a principal to disclose the row). -/
structure SettledRow where
  target : TargetId
  value : Nat
  witnesses : List Nat
  deriving DecidableEq, Repr

/-- Persisted footprint directory wire payload (`layers` may be empty). -/
structure FootprintWire where
  binding : Binding
  layers : List Nat
  deriving DecidableEq, Repr

/-- In-memory footprint scheduling index state. -/
structure FootprintIndex where
  layers : List Nat
  rebuild : Bool
  deriving DecidableEq, Repr

/-- Unified paged `BranchDerived` state (no `Live`/`Cold` split). -/
structure BranchHead where
  settled : List SettledRow
  rowEdges : List (RowKey × TargetId)
  regionEdges : List (RegionId × TargetId)
  footprints : FootprintIndex
  deriving DecidableEq, Repr

/-- One persisted checkpoint wire image (`put_heads` output). -/
structure CheckpointWire where
  settled : List SettledRow
  rowEdges : List (RowKey × TargetId)
  regionEdges : List (RegionId × TargetId)
  footprints : Option FootprintWire
  deriving DecidableEq, Repr

/-- Wire encoding of `FootprintIndex`: persists the binding even
    when `layers` is empty so reopen does not trigger a full-branch scan. -/
def wireFootprints (idx : FootprintIndex) (binding : Option Binding) : Option FootprintWire :=
  if idx.rebuild then
    none
  else
    binding.map fun b => ⟨b, idx.layers⟩

/-- Restoring `FootprintIndex` from `FootprintWire`: clears `rebuild`
    iff the stored binding matches the schema's current binding. -/
def takeFootprints (wire : Option FootprintWire) (expected : Option Binding) : FootprintIndex :=
  match wire, expected with
  | some w, some b =>
      if w.binding == b then ⟨w.layers, false⟩ else ⟨[], true⟩
  | _, _ => ⟨[], true⟩

/-- Serializing a `BranchHead` at checkpoint (`put_heads`). -/
def checkpointHead (head : BranchHead) (binding : Option Binding) : CheckpointWire :=
  { settled := head.settled
  , rowEdges := head.rowEdges
  , regionEdges := head.regionEdges
  , footprints := wireFootprints head.footprints binding
  }

/-- Reopening a `BranchHead` from a checkpoint (`take_heads`). -/
def reopenHead (wire : CheckpointWire) (binding : Option Binding) : BranchHead :=
  { settled := wire.settled
  , rowEdges := wire.rowEdges
  , regionEdges := wire.regionEdges
  , footprints := takeFootprints wire.footprints binding
  }

/-- A commit's touched rows and crossed spatial/ordered regions. -/
structure CommitDelta where
  touchedRows : List RowKey
  crossedRegions : List RegionId
  deriving DecidableEq, Repr

/-- Forward invalidation cone computed from paged `rowEdges` and `regionEdges`. -/
def invalidatedTargets (head : BranchHead) (delta : CommitDelta) : List TargetId :=
  let fromRows := (head.rowEdges.filter (fun e => delta.touchedRows.contains e.1)).map Prod.snd
  let fromRegions := (head.regionEdges.filter (fun e => delta.crossedRegions.contains e.1)).map Prod.snd
  fromRows ++ fromRegions

/-- Re-evaluating invalidated targets produces updated settled rows and witnesses. -/
def settleCommit (head : BranchHead) (delta : CommitDelta)
    (eval : TargetId → Nat × List Nat) : List SettledRow × Nat :=
  let dirty := invalidatedTargets head delta
  let directoryScans := if head.footprints.rebuild then 1 else 0
  let updated := head.settled.map fun row =>
    if dirty.contains row.target then
      let (v, ws) := eval row.target
      ⟨row.target, v, ws⟩
    else
      row
  (updated, directoryScans)

/-- Disclosure filter: principal `p` sees a settled row iff `canRead p w` holds
    for every witness `w` of that row. -/
def disclosedView (canRead : Principal → Nat → Bool) (p : Principal)
    (rows : List SettledRow) : List SettledRow :=
  rows.filter fun row => row.witnesses.all (canRead p)

/-- Checkpoint + reopen is an exact identity on `BranchHead` whenever the
    footprint index is clean and carries a matching schema binding. -/
theorem checkpoint_reopen_roundtrip (head : BranchHead) (b : Binding)
    (hClean : head.footprints.rebuild = false) :
    reopenHead (checkpointHead head (some b)) (some b) = head := by
  cases head with
  | mk settled rowEdges regionEdges fp =>
      cases fp with
      | mk layers rebuild =>
          simp only at hClean
          subst hClean
          simp [checkpointHead, reopenHead, wireFootprints, takeFootprints]

/-- Commit settlement after checkpoint + reopen produces the exact same settled
    outputs, witnesses, and disclosure view for every principal as warm
    settlement. -/
theorem post_checkpoint_settlement_equivalence
    (head : BranchHead) (b : Binding) (delta : CommitDelta)
    (eval : TargetId → Nat × List Nat)
    (canRead : Principal → Nat → Bool) (p : Principal)
    (hClean : head.footprints.rebuild = false) :
    let warm := settleCommit head delta eval
    let reopened := settleCommit (reopenHead (checkpointHead head (some b)) (some b)) delta eval
    reopened.1 = warm.1 ∧
    disclosedView canRead p reopened.1 = disclosedView canRead p warm.1 ∧
    reopened.2 = warm.2 := by
  have hRt := checkpoint_reopen_roundtrip head b hClean
  simp [hRt]

/-- Persisting an empty footprint binding (`layers = []`, `rebuild = false`)
    restores `rebuild = false` on reopen and executes `0` directory scans. -/
theorem empty_footprint_binding_reopen_zero_scans
    (settled : List SettledRow) (rowEdges : List (RowKey × TargetId))
    (regionEdges : List (RegionId × TargetId)) (b : Binding)
    (delta : CommitDelta) (eval : TargetId → Nat × List Nat) :
    let head : BranchHead := ⟨settled, rowEdges, regionEdges, ⟨[], false⟩⟩
    let reopened := reopenHead (checkpointHead head (some b)) (some b)
    reopened.footprints.rebuild = false ∧
    (settleCommit reopened delta eval).2 = 0 := by
  simp [checkpointHead, reopenHead, wireFootprints, takeFootprints, settleCommit]

/-- A mismatched binding on reopen forces `rebuild = true` so stale footprint
    layers are never trusted. -/
theorem mismatched_binding_forces_rebuild (idx : FootprintIndex) (b1 b2 : Binding)
    (hNe : b1 ≠ b2) :
    (takeFootprints (wireFootprints idx (some b1)) (some b2)).rebuild = true := by
  cases idx with
  | mk layers rebuild =>
      cases rebuild <;> simp [wireFootprints, takeFootprints, hNe]

/-!
## Conformance vector verified in Lean and replayed by Rust tests
-/

def sampleHead : BranchHead :=
  { settled := [⟨1, 10, [1]⟩, ⟨2, 20, [1, 2]⟩, ⟨3, 30, [2]⟩]
  , rowEdges := [(100, 1)]
  , regionEdges := [(500, 2)]
  , footprints := ⟨[], false⟩
  }

def sampleDelta : CommitDelta := ⟨[100], [500]⟩

def sampleEval : TargetId → Nat × List Nat
  | 1 => (11, [1])
  | 2 => (22, [1, 2])
  | t => (t * 10, [2])

def sampleCanRead : Principal → Nat → Bool
  | 0, w => w == 1
  | _, _ => true

/-- Expected `[warmValue1, warmValue2, warmScans, reopenedValue1, reopenedValue2,
    reopenedScans, principal0VisibleCountWarm, principal0VisibleCountReopened,
    principal1VisibleCountReopened]`. -/
def checkpointEquivVector : List Nat :=
  [11, 22, 0, 11, 22, 0, 1, 1, 3]

def observedCheckpointEquiv : List Nat :=
  let warm := settleCommit sampleHead sampleDelta sampleEval
  let reopened := settleCommit (reopenHead (checkpointHead sampleHead (some 42)) (some 42))
    sampleDelta sampleEval
  let valOf (rows : List SettledRow) (t : TargetId) : Nat :=
    (rows.find? (fun r => r.target == t)).map (·.value) |>.getD 0
  [ valOf warm.1 1
  , valOf warm.1 2
  , warm.2
  , valOf reopened.1 1
  , valOf reopened.1 2
  , reopened.2
  , (disclosedView sampleCanRead 0 warm.1).length
  , (disclosedView sampleCanRead 0 reopened.1).length
  , (disclosedView sampleCanRead 1 reopened.1).length
  ]

/-- Expected values of the rows disclosed to principal 0 warm and reopened,
    then to principal 1 warm and reopened. Principal 0 reads witness 1 alone,
    so neither the row it shares with witness 2 nor witness 2's own is there. -/
def disclosedValueVector : List (List Nat) :=
  [ [11], [11], [11, 22, 30], [11, 22, 30] ]

def observedDisclosedValues : List (List Nat) :=
  let warm := settleCommit sampleHead sampleDelta sampleEval
  let reopened := settleCommit (reopenHead (checkpointHead sampleHead (some 42)) (some 42))
    sampleDelta sampleEval
  let shown (p : Principal) (rows : List SettledRow) : List Nat :=
    (disclosedView sampleCanRead p rows).map (·.value)
  [shown 0 warm.1, shown 0 reopened.1, shown 1 warm.1, shown 1 reopened.1]

theorem disclosed_values_conform : observedDisclosedValues = disclosedValueVector := by decide

theorem checkpoint_equiv_conforms : observedCheckpointEquiv = checkpointEquivVector := by decide


structure Projection where
  exact : Nat
  observed : Nat
  seen : Nat
  selector : Bool
  deriving DecidableEq

def selected (r : Projection) := if r.selector then r.observed else r.exact

abbrev ProjectionWire := (Nat × Nat) × (Nat × Bool)

def persist (r : Projection) : ProjectionWire :=
  ((r.exact, r.observed), (r.seen, r.selector))

def restore (wire : ProjectionWire) : Projection :=
  ⟨wire.1.1, wire.1.2, wire.2.1, wire.2.2⟩

theorem projection_survives_hydration (r : Projection) :
    restore (persist r) = r ∧
    selected (restore (persist r)) = (if r.selector then r.observed else r.exact) := by
  exact ⟨rfl, rfl⟩

#print axioms projection_survives_hydration

end PostCheckpointEquivalence
