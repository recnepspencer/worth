/-!
# Paged `worth-signal` reverse edges and dynamic keyed child node early cutoff

Models two core properties of the unified paged `worth-signal` engine:

1. **Paged reverse-edge equivalence (`extend_cone_paged_eq_in_memory`)**:
   A paged `EdgeStore` maintained by `apply_edge_deltas` (point/range readers,
   index-region readers, and produced-key owners) produces the exact same
   transitive forward cone as the in-memory reverse index under `extend_cone`.
   Dropping a region edge during `apply_edge_deltas` breaks this invariant.

2. **Dynamic keyed child node isolation and early cutoff
   (`keyed_child_node_early_cutoff`)**:
   A parent node publishes a keyed map of `(key -> payload)` children; each
   child runs as its own independent `worth-signal` node. Editing an input read
   only by child `k` marks only child `k` (zero sibling evaluations, zero
   replayed sibling reads). When child `k` recomputes and produces an equal
   value/sub-child payload, downstream sub-children stay clean and never run,
   while the settled state equals from-scratch evaluation.
-/

/- Assumptions & Code-Path Map
System guarantee: paged forward-cone invalidation over `EdgeStore` equals
in-memory `extend_cone`, and dynamic keyed child nodes preserve sibling
isolation and early cutoff across parent/child settlement.

Assumptions:
  A1 `EdgeStore` exposes `readers_of_row`, `readers_of_region`, and
     `apply_edge_deltas`, and `extend_cone_with_store` walks transitive
     dependents via each reached reader's produced key
     (crates/worth-signal/src/graph/storage.rs `EdgeStore`,
     `extend_cone_with_store`, `EdgeDelta`, `EdgeSeed`).
  A2 In-memory marking walks transitive dependents over the graph's reverse
     edges (crates/worth-signal/src/graph/commit.rs `Marking`).
  A3 `PagedEdgeStore` implements `EdgeStore` over persistent `worth-ptree`
     interval, region, and producer-owner trees, keeping one interval per
     `(reader, low)`: `PutRange` replaces it and `RemoveRange` drops it,
     whatever its high bound was, and every other reader's stays
     (crates/worth-relational/src/derived/edge_store.rs `PagedEdgeStore`).
  A4 `Backing` seeds `extend_cone_with_store` from changed rows, crossed
     regions, and replaced targets without loading the full graph
     (crates/worth-relational/src/derived/backing.rs `Backing`).
  A5 `reconcile_children` diffs parent-published `(key -> payload)` maps,
     leaving unchanged `(key, payload)` children untouched and retiring dropped
     children recursively
     (crates/worth-relational/src/derived/children.rs `DerivedState`).

Rust witnesses:
  crates/worth-relational/tests/suite/producer_fences/paged_ranges.rs::a_shrunk_or_dropped_range_wakes_only_the_readers_the_model_keeps
  courts/cad-graph-court/tests/suite/supplier_settled_pairs/cutoff_vectors.rs::each_edit_runs_the_callbacks_the_lean_vector_allows_and_replays_no_sibling
  crates/worth-signal/tests/suite/paged_edge_vectors.rs::paged_edge_store_forward_cone_matches_lean_vector
  crates/worth-signal/tests/suite/paged_edge_vectors.rs::range_replacement_matches_lean_vector
-/

namespace WorthSignal

abbrev RowKey := Nat
abbrev RegionId := Nat
abbrev ReaderId := Nat

/-- One reverse-edge delta applied to both the in-memory and paged edge stores. -/
inductive EdgeDelta where
  | putRange (reader : ReaderId) (lo hi : RowKey)
  | removeRange (reader : ReaderId) (lo hi : RowKey)
  | putRegion (reader : ReaderId) (region : RegionId)
  | removeRegion (reader : ReaderId) (region : RegionId)
  | putProducer (key : RowKey) (reader : ReaderId)
  | removeProducer (key : RowKey)
  deriving DecidableEq, Repr

/-- One invalidation seed entering the forward cone walk. -/
inductive EdgeSeed where
  | row (key : RowKey)
  | region (region : RegionId)
  | reader (reader : ReaderId)
  deriving DecidableEq, Repr

/-- In-memory reverse-edge representation (reference semantics). -/
structure InMemEdges where
  ranges : List (ReaderId × RowKey × RowKey)
  regions : List (ReaderId × RegionId)
  owners : List (RowKey × ReaderId)
  deriving DecidableEq, Repr

/-- Paged `EdgeStore` representation backed by persistent trees. -/
structure PagedEdges where
  rangeTree : List (ReaderId × RowKey × RowKey)
  regionTree : List (ReaderId × RegionId)
  ownerTree : List (RowKey × ReaderId)
  deriving DecidableEq, Repr

def emptyInMem : InMemEdges := ⟨[], [], []⟩
def emptyPaged : PagedEdges := ⟨[], [], []⟩

/-- Whether `x` is `reader`'s range starting at `lo`. A reader holds at most
    one range per low bound, whatever its high bound. -/
def rangeAt (r : ReaderId) (lo : RowKey) (x : ReaderId × RowKey × RowKey) : Bool :=
  x.1 == r && x.2.1 == lo

def applyInMemDelta (e : InMemEdges) : EdgeDelta → InMemEdges
  | .putRange r lo hi =>
      { e with ranges := (r, lo, hi) :: e.ranges.filter (fun x => !rangeAt r lo x) }
  | .removeRange r lo _ =>
      { e with ranges := e.ranges.filter (fun x => !rangeAt r lo x) }
  | .putRegion r g =>
      { e with regions := (r, g) :: e.regions.filter (fun x => x != (r, g)) }
  | .removeRegion r g =>
      { e with regions := e.regions.filter (fun x => x != (r, g)) }
  | .putProducer k r =>
      { e with owners := (k, r) :: e.owners.filter (fun x => x.1 != k) }
  | .removeProducer k =>
      { e with owners := e.owners.filter (fun x => x.1 != k) }

def applyPagedDelta (p : PagedEdges) : EdgeDelta → PagedEdges
  | .putRange r lo hi =>
      { p with rangeTree := (r, lo, hi) :: p.rangeTree.filter (fun x => !rangeAt r lo x) }
  | .removeRange r lo _ =>
      { p with rangeTree := p.rangeTree.filter (fun x => !rangeAt r lo x) }
  | .putRegion r g =>
      { p with regionTree := (r, g) :: p.regionTree.filter (fun x => x != (r, g)) }
  | .removeRegion r g =>
      { p with regionTree := p.regionTree.filter (fun x => x != (r, g)) }
  | .putProducer k r =>
      { p with ownerTree := (k, r) :: p.ownerTree.filter (fun x => x.1 != k) }
  | .removeProducer k =>
      { p with ownerTree := p.ownerTree.filter (fun x => x.1 != k) }

def applyInMemDeltas (e : InMemEdges) (ds : List EdgeDelta) : InMemEdges :=
  ds.foldl applyInMemDelta e

def applyPagedDeltas (p : PagedEdges) (ds : List EdgeDelta) : PagedEdges :=
  ds.foldl applyPagedDelta p

/-- Semantic agreement between a paged `EdgeStore` and an in-memory graph. -/
def StoresAgree (e : InMemEdges) (p : PagedEdges) : Prop :=
  e.ranges = p.rangeTree ∧ e.regions = p.regionTree ∧ e.owners = p.ownerTree

theorem apply_delta_preserves_agreement (e : InMemEdges) (p : PagedEdges) (d : EdgeDelta)
    (h : StoresAgree e p) :
    StoresAgree (applyInMemDelta e d) (applyPagedDelta p d) := by
  rcases h with ⟨h1, h2, h3⟩
  cases d <;> simp [StoresAgree, applyInMemDelta, applyPagedDelta, h1, h2, h3]

theorem apply_edge_deltas_preserves_agreement (e : InMemEdges) (p : PagedEdges)
    (ds : List EdgeDelta) (h : StoresAgree e p) :
    StoresAgree (applyInMemDeltas e ds) (applyPagedDeltas p ds) := by
  induction ds generalizing e p with
  | nil => exact h
  | cons d rest ih =>
      exact ih _ _ (apply_delta_preserves_agreement e p d h)

/-- Putting a second range of the same reader and low bound leaves nothing of
    the first, so a shrunk range no longer wakes on the rows it gave up. -/
theorem put_range_replaces_same_low (p : PagedEdges) (r : ReaderId) (lo hi hi' : RowKey) :
    applyPagedDelta (applyPagedDelta p (.putRange r lo hi)) (.putRange r lo hi') =
      applyPagedDelta p (.putRange r lo hi') := by
  simp [applyPagedDelta, rangeAt, List.filter_filter]

/-- Removing a range needs its reader and low bound alone. -/
theorem remove_range_ignores_high (p : PagedEdges) (r : ReaderId) (lo hi hi' : RowKey) :
    applyPagedDelta (applyPagedDelta p (.putRange r lo hi)) (.removeRange r lo hi') =
      applyPagedDelta p (.removeRange r lo hi') := by
  simp [applyPagedDelta, rangeAt, List.filter_filter]

/-- Every range of another reader or low bound survives a replacement. -/
theorem put_range_preserves_siblings (p : PagedEdges) (r : ReaderId) (lo hi : RowKey)
    (x : ReaderId × RowKey × RowKey) (hx : rangeAt r lo x = false) :
    x ∈ (applyPagedDelta p (.putRange r lo hi)).rangeTree ↔ x ∈ p.rangeTree := by
  have hne : x ≠ (r, lo, hi) := by
    intro h
    simp [h, rangeAt] at hx
  simp [applyPagedDelta, hx, hne]

def readersOfRowInMem (e : InMemEdges) (k : RowKey) : List ReaderId :=
  (e.ranges.filter (fun x => decide (x.2.1 ≤ k ∧ k ≤ x.2.2))).map Prod.fst

def readersOfRegionInMem (e : InMemEdges) (g : RegionId) : List ReaderId :=
  (e.regions.filter (fun x => x.2 == g)).map Prod.fst

def readersOfRowPaged (p : PagedEdges) (k : RowKey) : List ReaderId :=
  (p.rangeTree.filter (fun x => decide (x.2.1 ≤ k ∧ k ≤ x.2.2))).map Prod.fst

def readersOfRegionPaged (p : PagedEdges) (g : RegionId) : List ReaderId :=
  (p.regionTree.filter (fun x => x.2 == g)).map Prod.fst

def dedupPush (acc : List ReaderId) (xs : List ReaderId) : List ReaderId × List ReaderId :=
  xs.foldl
    (fun (seen, added) r =>
      if seen.contains r then (seen, added) else (seen ++ [r], added ++ [r]))
    (acc, [])

def collectSeedInMem (e : InMemEdges) : EdgeSeed → List ReaderId
  | .row k => readersOfRowInMem e k
  | .region g => readersOfRegionInMem e g
  | .reader r => [r]

def collectSeedPaged (p : PagedEdges) : EdgeSeed → List ReaderId
  | .row k => readersOfRowPaged p k
  | .region g => readersOfRegionPaged p g
  | .reader r => [r]

def stepCone (readersOfRow : RowKey → List ReaderId) (outputOf : ReaderId → Option RowKey) :
    Nat → List ReaderId → List ReaderId → List ReaderId
  | 0, seen, _ => seen
  | _, seen, [] => seen
  | fuel + 1, seen, r :: rest =>
      match outputOf r with
      | none => stepCone readersOfRow outputOf fuel seen rest
      | some k =>
          let (seen', added) := dedupPush seen (readersOfRow k)
          stepCone readersOfRow outputOf fuel seen' (rest ++ added)

def extendConeInMem (e : InMemEdges) (outputOf : ReaderId → Option RowKey)
    (fuel : Nat) (seeds : List EdgeSeed) : List ReaderId :=
  let direct := seeds.flatMap (collectSeedInMem e)
  let (seen, frontier) := dedupPush [] direct
  stepCone (readersOfRowInMem e) outputOf fuel seen frontier

def extendConePaged (p : PagedEdges) (outputOf : ReaderId → Option RowKey)
    (fuel : Nat) (seeds : List EdgeSeed) : List ReaderId :=
  let direct := seeds.flatMap (collectSeedPaged p)
  let (seen, frontier) := dedupPush [] direct
  stepCone (readersOfRowPaged p) outputOf fuel seen frontier

/-- Paged `extend_cone_with_store` produces the exact same forward cone as
    in-memory `extend_cone` after any sequence of `EdgeDelta` applications. -/
theorem extend_cone_paged_eq_in_memory
    (deltas : List EdgeDelta) (outputOf : ReaderId → Option RowKey)
    (fuel : Nat) (seeds : List EdgeSeed) :
    extendConePaged (applyPagedDeltas emptyPaged deltas) outputOf fuel seeds =
      extendConeInMem (applyInMemDeltas emptyInMem deltas) outputOf fuel seeds := by
  have hAgree : StoresAgree (applyInMemDeltas emptyInMem deltas)
      (applyPagedDeltas emptyPaged deltas) :=
    apply_edge_deltas_preserves_agreement emptyInMem emptyPaged deltas ⟨rfl, rfl, rfl⟩
  rcases hAgree with ⟨hRanges, hRegions, _⟩
  have hRow : readersOfRowPaged (applyPagedDeltas emptyPaged deltas) =
      readersOfRowInMem (applyInMemDeltas emptyInMem deltas) := by
    funext k
    simp [readersOfRowPaged, readersOfRowInMem, hRanges]
  have hSeed : collectSeedPaged (applyPagedDeltas emptyPaged deltas) =
      collectSeedInMem (applyInMemDeltas emptyInMem deltas) := by
    funext s
    cases s <;> simp [collectSeedPaged, collectSeedInMem, readersOfRowPaged,
      readersOfRowInMem, readersOfRegionPaged, readersOfRegionInMem, hRanges, hRegions]
  simp [extendConePaged, extendConeInMem, hRow, hSeed]

/-!
## Dynamic Keyed Child Nodes: Sibling Isolation and Early Cutoff
-/

abbrev ChildKey := Nat
abbrev Payload := Nat

/-- One child node's cached settlement state: its published payload, its own
    computed output, and its optional sub-child (e.g., `Detail` or deeper step). -/
structure ChildMemo where
  payload : Payload
  output : Nat
  subOutput : Nat
  deriving DecidableEq, Repr

/-- Per-child evaluation model: `decide(payload, partnerInput)` outputs a value,
    and `detail(openVal, detailInput)` computes the downstream sub-child output. -/
structure ChildProgram where
  decide : Payload → Nat → Nat
  detail : Nat → Nat → Nat

/-- Input state for all partners: open field (`partner`) and restricted field (`detail`). -/
structure PartnerInputs where
  openField : ChildKey → Nat
  detailField : ChildKey → Nat

/-- From-scratch settlement of one keyed child node. -/
def scratchChild (prog : ChildProgram) (inp : PartnerInputs)
    (payload : Payload) (k : ChildKey) : ChildMemo :=
  let out := prog.decide payload (inp.openField k)
  let sub := prog.detail out (inp.detailField k)
  ⟨payload, out, sub⟩

/-- Incremental settlement of one keyed child node when `dirtyOpen` or
    `dirtyDetail` indicates whether this child's tracked inputs changed.
    Returns `(newMemo, decideRuns, detailRuns, replayedSiblingReads)`. -/
def settleChild (prog : ChildProgram) (inp : PartnerInputs)
    (old : ChildMemo) (k : ChildKey) (newPayload : Payload)
    (dirtyOpen dirtyDetail : Bool) : ChildMemo × Nat × Nat × Nat :=
  let payloadChanged := old.payload != newPayload
  if !payloadChanged && !dirtyOpen && !dirtyDetail then
    (old, 0, 0, 0)
  else if !payloadChanged && !dirtyOpen && dirtyDetail then
    -- Only detail input changed: `Detail(k)` runs without re-running `Decide(k)`.
    let sub := prog.detail old.output (inp.detailField k)
    (⟨old.payload, old.output, sub⟩, 0, 1, 0)
  else
    -- `Decide(k)` runs; if its output matches `old.output` and `dirtyDetail` is false,
    -- early cutoff skips `Detail(k)` completely!
    let out := prog.decide newPayload (inp.openField k)
    if out == old.output && !dirtyDetail then
      (⟨newPayload, out, old.subOutput⟩, 1, 0, 0)
    else
      let sub := prog.detail out (inp.detailField k)
      (⟨newPayload, out, sub⟩, 1, 1, 0)

/-- Editing partner `target`'s open field:
    1. Every sibling `k ≠ target` runs 0 decide callbacks, 0 detail callbacks,
       and 0 replayed sibling reads, preserving its exact scratch state.
    2. For `target`, if `decide` produces the same output (early cutoff),
       `detail` runs 0 times (`detailRuns = 0`), and the resulting memo equals
       from-scratch evaluation. -/
theorem keyed_child_node_early_cutoff
    (prog : ChildProgram) (before after : PartnerInputs)
    (payloads : ChildKey → Payload) (target : ChildKey)
    (hOtherOpen : ∀ k, k ≠ target → after.openField k = before.openField k)
    (hDetailSame : ∀ k, after.detailField k = before.detailField k) :
    (∀ k, k ≠ target →
      let old := scratchChild prog before (payloads k) k
      settleChild prog after old k (payloads k) false false =
        (scratchChild prog after (payloads k) k, 0, 0, 0)) ∧
    (let old := scratchChild prog before (payloads target) target
     let res := settleChild prog after old target (payloads target) true false
     res.1 = scratchChild prog after (payloads target) target ∧
     res.2.1 = 1 ∧
     res.2.2.2 = 0 ∧
     (prog.decide (payloads target) (after.openField target) = old.output → res.2.2.1 = 0)) := by
  constructor
  · intro k hk
    simp [settleChild, scratchChild, hOtherOpen k hk, hDetailSame k]
  · simp only [settleChild, scratchChild, bne_self_eq_false, Bool.not_true,
      Bool.not_false, Bool.and_true]
    by_cases hEq : prog.decide (payloads target) (after.openField target) =
        prog.decide (payloads target) (before.openField target)
    · simp [hEq, hDetailSame target]
    · simp [hEq]

/-!
## Conformance vectors verified in Lean and replayed by Rust tests
-/

def sampleDeltas : List EdgeDelta :=
  [ .putRange 1 10 10
  , .putProducer 100 1
  , .putRegion 2 50
  , .putProducer 200 2
  , .putRange 3 200 200
  , .putProducer 300 3
  ]

def sampleOutputOf : ReaderId → Option RowKey
  | 1 => some 100
  | 2 => some 200
  | 3 => some 300
  | _ => none

/-- Expected forward cones for:
    1. Row seed 10 -> `[1]`
    2. Region seed 50 -> `[2, 3]` (region reader 2 cascades via produced key 200 to reader 3)
    3. Row seed 10 + Region seed 50 -> `[1, 2, 3]` -/
def pagedConeVector : List (List Nat) :=
  [ [1], [2, 3], [1, 2, 3] ]

def observedPagedCones : List (List Nat) :=
  let p := applyPagedDeltas emptyPaged sampleDeltas
  [ extendConePaged p sampleOutputOf 8 [.row 10]
  , extendConePaged p sampleOutputOf 8 [.region 50]
  , extendConePaged p sampleOutputOf 8 [.row 10, .region 50]
  ]

theorem paged_cone_conforms : observedPagedCones = pagedConeVector := by decide

/-- One reader's range shrinking, one leaving, and what they share the store
    with. Readers 1 and 2 are two outputs of one subject; 3 is another's. -/
def rangeSteps : List (List EdgeDelta) :=
  [ [.putRange 1 10 30, .putRange 2 10 30, .putRange 3 10 30]
  , [.putRange 1 10 15, .putRange 2 10 15]
  , [.removeRange 2 10 15]
  , [.removeRange 3 10 30]
  ]

/-- After each step, the readers of row 12 and of row 20. -/
def rangeReplacementVector : List (List Nat) :=
  [ [1, 2, 3], [1, 2, 3]
  , [1, 2, 3], [3]
  , [1, 3], [3]
  , [1], []
  ]

def observedRangeReplacement : List (List Nat) :=
  let readers (p : PagedEdges) (k : RowKey) : List Nat :=
    (List.range 4).filter (fun r => (readersOfRowPaged p k).contains r)
  let steps := rangeSteps.foldl
    (fun (p, seen) deltas =>
      let next := applyPagedDeltas p deltas
      (next, seen ++ [readers next 12, readers next 20]))
    (emptyPaged, [])
  steps.2

theorem range_replacement_conforms :
    observedRangeReplacement = rangeReplacementVector := by decide

def clampProg : ChildProgram :=
  { decide := fun _ x => if x > 100 then 100 else x
  , detail := fun openVal cost => openVal + cost
  }

/-- Expected `(decideRuns, detailRuns, replayedSiblingReads, output, subOutput)` for:
    1. Unchanged sibling `k = 1`
    2. Target `k = 0` edited `101 -> 102` (clamped early cutoff -> `detailRuns = 0`)
    3. Target `k = 0` edited `101 -> 50` (changed -> `decideRuns = 1, detailRuns = 1`)
    4. Target `k = 0` detail-only edit (`cost: 5 -> 9` -> `decideRuns = 0, detailRuns = 1`) -/
def keyedChildCutoffVector : List (List Nat) :=
  [ [0, 0, 0, 100, 105]
  , [1, 0, 0, 100, 105]
  , [1, 1, 0, 50, 55]
  , [0, 1, 0, 100, 109]
  ]

def observeChild (r : ChildMemo × Nat × Nat × Nat) : List Nat :=
  [r.2.1, r.2.2.1, r.2.2.2, r.1.output, r.1.subOutput]

def observedKeyedChildren : List (List Nat) :=
  let base : PartnerInputs := ⟨fun _ => 101, fun _ => 5⟩
  let old0 := scratchChild clampProg base 1 0
  let old1 := scratchChild clampProg base 1 1
  let cutInp : PartnerInputs := ⟨fun k => if k == 0 then 102 else 101, fun _ => 5⟩
  let chgInp : PartnerInputs := ⟨fun k => if k == 0 then 50 else 101, fun _ => 5⟩
  let detInp : PartnerInputs := ⟨fun _ => 101, fun k => if k == 0 then 9 else 5⟩
  [ observeChild (settleChild clampProg cutInp old1 1 1 false false)
  , observeChild (settleChild clampProg cutInp old0 0 1 true false)
  , observeChild (settleChild clampProg chgInp old0 0 1 true false)
  , observeChild (settleChild clampProg detInp old0 0 1 false true)
  ]

theorem keyed_child_cutoff_conforms : observedKeyedChildren = keyedChildCutoffVector := by decide

end WorthSignal
