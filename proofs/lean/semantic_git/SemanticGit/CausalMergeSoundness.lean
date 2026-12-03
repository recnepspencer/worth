import SemanticGit.DiffNonInterference

/-!
# Currency of original causal reads and conditional projections

proof-mirror: crates/worth-merge-algebra/src/causal_recompute.rs:8-44 sha256:e56e84edfb4acde76b025ad41e6b2420a2f4e5bff25e19d2cce130dfeadedc53
proof-mirror: workspaces/worth-query/crates/worth-query-execution-attempt/src/domain_computation/primary_graph/workflow/merge/evidence.rs:202-224 sha256:700af3b93653c87e1efb8fc9da6330b9f0930f613f2a633eeab1bfccda50b8c5

proof-mirror: crates/worth-merge-algebra/src/conditional_node_merge.rs:6-74 sha256:3495bb7b3c7dd33f86036c3ab4eda85135759a95581ef48bb7aeff9e197cf549

proof-mirror: crates/worth-merge-algebra/src/causal_recompute.rs:46-162 sha256:c2cab0a148d660ca3f4a538e1b989130f1aefe5bce6913dd3f728cd2c5911d6f

proof-mirror: workspaces/worth-query/crates/worth-query-execution/src/domain_computation/primary_graph/product_operation/branch_merge/impact.rs:181-244 sha256:5db3b7864737d33dee152d2a6185eff608598fb04eafde60611b3b7f23b91a1d
proof-mirror: workspaces/worth-query/crates/worth-query-execution/src/domain_computation/primary_graph/product_operation/branch_merge/recompute.rs:221-276 sha256:c30268d1fe5ad9c77a551d8d3c3d67e6bec819e9cc378f3fb63488877f1f6047
proof-mirror: workspaces/worth-query/crates/worth-query-execution/src/domain_computation/primary_graph/product_operation/branch_merge/derived_touches.rs:132-142 sha256:6383bcc68a5f35c819419e1099dea8178032593d25e912f31bdf3ae4d1f6c508
proof-mirror: workspaces/worth-query/crates/worth-query-execution-query/src/domain_computation/primary_graph/application_contribution/producer/registry/fresh_evaluation.rs:71-109 sha256:d00a3627102bd09fead1c28f12186adfebde5fd3e32d4f8eb774c680c5c4d2bb
proof-mirror: workspaces/worth-query/crates/worth-query-execution/src/domain_computation/primary_graph/product_operation/branch_merge/recompute.rs:206-212 sha256:afb6ce90d15b3a917911db041ca4222fd7fe45583db2a6454aae8c8e18bbd168

Read identity, alignment and access to the original observation are premises of
the value comparison. Revision coordinates identify the original observation.

`settleOutput` settles a value by comparing read images, as workflow evidence
does. A merge settles a derived output by `settleRetained`: it sets aside what a
fresh-evaluating producer derived (`setsAside`), so the target's cached output
is the producer's own evaluation of its observed inputs; the fresh-family
predicate requires a fresh producer for every applicable profile and posture.
A settlement-only producer can provide that evaluation when the ordinary
producer reconciles prior identities. The settling commit
marks it when the lineage cannot call its reads clean (`moved`), and the demand
that derives it again evaluates the merged inputs. `selectFrom` is `select_affected_outputs`.
`selectedInOrder` is `selected_in_order` once its positions are ranked
consumed-first: the ranking reads installed declarations only, so the model
takes `changed` and `parents` already ranked. `affected` (the outputs a merge
derives again) and `affected_in_order` (the families `merge_impact` names)
both select through it. `impactOf` is `merge_impact` over the preview's shown
changes. `Currentness`, `moved`, `setsAside`, `settleRetained` and
`OutputRead` mirror the derived-output path a merge ships: the output
lineage's currentness of each retained output, the set-aside predicate, and
fresh-evaluation admission.
-/

namespace SemanticGit.CausalMergeSoundness

abbrev ReadImage := Option (List Nat)

def verifyCurrency : List ReadImage → List ReadImage → Bool
  | [], [] => true
  | a :: as, b :: bs => (a == b) && verifyCurrency as bs
  | _, _ => false

theorem UnifiedCausalStalenessSound (observed merged : List ReadImage) :
    verifyCurrency observed merged = true ↔ observed = merged := by
  induction observed generalizing merged with
  | nil => cases merged <;> simp [verifyCurrency]
  | cons head tail ih =>
      cases merged <;> simp [verifyCurrency, ih]

-- Here `observed` and `merged` are complete, identity-aligned authored
-- inputs for one deterministic producer. `cached` is its admitted value.
def settleOutput (evaluate : List ReadImage → Nat) (cached : Nat)
    (observed merged : List ReadImage) : Nat :=
  if verifyCurrency observed merged then cached else evaluate merged

theorem MergedDerivedEqualsFreshEval
    (evaluate : List ReadImage → Nat) (cached : Nat) (observed merged : List ReadImage)
    (previouslyCurrent : cached = evaluate observed) :
    settleOutput evaluate cached observed merged = evaluate merged := by
  unfold settleOutput
  split
  · rename_i current
    rw [previouslyCurrent, (UnifiedCausalStalenessSound observed merged).mp current]
  · rfl

def reconcileArm (previous selected : Option Nat) : Option Nat × Option Nat :=
  (selected, if previous = selected then none else previous)

def retireInactiveArmProjection (rows : List (Nat × Nat)) (selected : Option Nat) :
    List (Nat × Nat) :=
  rows.filter (fun row => some row.1 == selected)

theorem ConditionalArmProjectionMatchesPostMergeCondition (previous selected : Option Nat) :
    (reconcileArm previous selected).1 = selected ∧
    (reconcileArm previous selected).2 =
      (if previous = selected then none else previous) := by
  simp [reconcileArm]

theorem InactiveConditionalArmRetiredCleanly
    (rows : List (Nat × Nat)) (selected : Option Nat) (row : Nat × Nat) :
    row ∈ retireInactiveArmProjection rows selected ↔ row ∈ rows ∧ some row.1 = selected := by
  simp [retireInactiveArmProjection]

def selectFrom (selected : List Bool) : List (Bool × List Nat) → Option (List Bool)
  | [] => some selected
  | (changed, parents) :: rest =>
    if parents.all (· < selected.length) then
      let affected := changed || parents.any (fun parent => selected[parent]? == some true)
      selectFrom (selected ++ [affected]) rest
    else none

def selectAffectedOutputs (changed : List Bool) (parents : List (List Nat)) :
    Option (List Bool) :=
  if changed.length = parents.length then selectFrom [] (changed.zip parents) else none

theorem selectAffectedFollowsEarlierDependencies
    (selected : List Bool) (changed : Bool) (parents : List Nat)
    (rest : List (Bool × List Nat))
    (ordered : parents.all (· < selected.length) = true) :
    selectFrom selected ((changed, parents) :: rest) =
      selectFrom (selected ++ [changed || parents.any (fun parent => selected[parent]? == some true)]) rest := by
  simp [selectFrom, ordered]

/-- Rust `selected_in_order` over ranked positions. Positions that consume each
other have no order, so then every one is selected once any changed. -/
def selectedInOrder (changed : List Bool) (parents : List (List Nat)) : List Bool :=
  (selectAffectedOutputs changed parents).getD
    (List.replicate changed.length (changed.any id))

theorem selectFromSelectsNothingUnchanged :
    ∀ (rest : List (Bool × List Nat)) (selected : List Bool) (result : List Bool),
      (∀ b ∈ selected, b = false) → (∀ entry ∈ rest, entry.1 = false) →
      selectFrom selected rest = some result → ∀ b ∈ result, b = false := by
  intro rest
  induction rest with
  | nil =>
    intro selected result hs _ h
    simp [selectFrom] at h
    subst h
    exact hs
  | cons entry rest ih =>
    intro selected result hs hr h
    obtain ⟨changed, parents⟩ := entry
    have hc : changed = false := hr (changed, parents) (by simp)
    subst hc
    simp only [selectFrom] at h
    split at h
    · have hany : (parents.any fun parent => selected[parent]? == some true) = false := by
        rw [List.any_eq_false]
        intro parent _
        cases hget : selected[parent]? with
        | none => simp
        | some b =>
          have : b = false := hs b (List.mem_of_getElem? hget)
          simp [this]
      rw [hany] at h
      refine ih (selected ++ [false]) result ?_ ?_ h
      · intro b hb
        rcases List.mem_append.mp hb with hb | hb
        · exact hs b hb
        · simpa using hb
      · intro e he
        exact hr e (by simp [he])
    · cases h

/-- A merge that moved no read derives nothing again and names no family. -/
theorem SelectedInOrderSelectsNothingUnchanged (changed : List Bool)
    (parents : List (List Nat)) (unchanged : ∀ b ∈ changed, b = false) :
    ∀ b ∈ selectedInOrder changed parents, b = false := by
  unfold selectedInOrder selectAffectedOutputs
  split
  · rename_i lengths
    cases h : selectFrom [] (changed.zip parents) with
    | none =>
      have hany : changed.any id = false := by
        rw [List.any_eq_false]
        intro b hb
        simp [unchanged b hb]
      simp [hany]
    | some result =>
      simp only [Option.getD_some]
      refine selectFromSelectsNothingUnchanged (changed.zip parents) [] result
        (by simp) ?_ h
      intro entry he
      exact unchanged entry.1 (List.of_mem_zip he).1
  · have hany : changed.any id = false := by
      rw [List.any_eq_false]
      intro b hb
      simp [unchanged b hb]
    simp [hany]

/-- Rust `merge_impact`: which declared reads a merge can change. Each read sees
some of the shown changes and consumes reads; it is affected when it sees one,
or consumes an affected read. -/
def impactOf {Shown : Type} (sees : Nat → Shown → Bool) (parents : List (List Nat))
    (shown : List Shown) : List Bool :=
  selectedInOrder ((List.range parents.length).map fun read => shown.any (sees read))
    parents

/-! ## Derived output settlement, as it ships

`settleOutput` above compares read images, as workflow evidence does. A merge
settles a derived output through the output lineage instead, and these model
that path. -/

/-- Rust `SourceSettlementCurrentness`: what the output lineage says of one
retained output's reads at the settled head. -/
inductive Currentness where
  | clean
  | dirty
  | fullVerificationRequired
deriving DecidableEq, Repr

/-- Rust `retained`: an output the lineage cannot call clean moved, and is
derived again. -/
def moved : Currentness → Bool
  | .clean => false
  | .dirty | .fullVerificationRequired => true

/-- Rust `DerivedTouches::sets_aside`: a commit one producer published alone,
of a family every producer of which evaluates fresh. -/
def setsAside (fresh : String → Bool) (produced : Option String) : Bool :=
  produced.any fresh

theorem SetAsideOnlyFreshProducerCommits (fresh : String → Bool) (produced : Option String) :
    setsAside fresh produced = true ↔ ∃ family, produced = some family ∧ fresh family = true := by
  cases produced <;> simp [setsAside]

/-- One retained output once the settling commit lands: kept where the lineage
calls its reads clean, else derived again from the merged inputs. -/
def settleRetained (evaluate : List ReadImage → Nat) (cached : Nat) (current : Currentness)
    (merged : List ReadImage) : Nat :=
  if moved current then evaluate merged else cached

/-- The lineage's invalidation soundness is its own premise: it calls an output
clean only where the reads it observed are the merged ones. Given that, every
retained output the settlement keeps or derives again is what a fresh
evaluation of the merged inputs gives. -/
theorem LineageSettlementEqualsFreshEval (evaluate : List ReadImage → Nat) (cached : Nat)
    (current : Currentness) (observed merged : List ReadImage)
    (previouslyCurrent : cached = evaluate observed)
    (cleanSound : current = .clean → observed = merged) :
    settleRetained evaluate cached current merged = evaluate merged := by
  cases current with
  | clean => simp [settleRetained, moved, previouslyCurrent, cleanSound rfl]
  | dirty => simp [settleRetained, moved]
  | fullVerificationRequired => simp [settleRetained, moved]

/-- Rust `OutputRead`: what one read of a fresh-evaluating producer's operation
reveals of its prior output. -/
inductive OutputRead where
  | elsewhere
  | identity
  | fields (whole : Bool) (paths : List Nat)
  | unbounded

/-- Rust `admits_read`. -/
def admitsRead (written : Nat → Bool) : OutputRead → Bool
  | .elsewhere | .identity => true
  | .fields whole paths => !whole && !paths.isEmpty && paths.all written
  | .unbounded => false

/-- Rust `admits_operation`: each read with the fields its own aspect is
written in. -/
def admitsOperation (reads : List (OutputRead × (Nat → Bool))) (external : Bool) : Bool :=
  !external && reads.all (fun read => admitsRead read.2 read.1)

/-- An admitted fresh evaluation has no external effect, reads no edge or
closure of its output, and of its output's fields reads only ones it writes
again: no value an earlier run wrote survives into the next. -/
theorem FreshAdmissionReadsOnlyOverwrittenFields
    (reads : List (OutputRead × (Nat → Bool))) (external : Bool)
    (admitted : admitsOperation reads external = true) :
    external = false ∧ (∀ written, (OutputRead.unbounded, written) ∉ reads) ∧
      ∀ whole paths written, (OutputRead.fields whole paths, written) ∈ reads →
        whole = false ∧ ∀ path ∈ paths, written path = true := by
  simp only [admitsOperation, Bool.and_eq_true, Bool.not_eq_true', List.all_eq_true] at admitted
  obtain ⟨noEffect, each⟩ := admitted
  refine ⟨noEffect, fun written mem => by simpa [admitsRead] using each _ mem, ?_⟩
  intro whole paths written mem
  have read := each _ mem
  simp only [admitsRead, Bool.and_eq_true, Bool.not_eq_true', List.all_eq_true] at read
  exact ⟨read.1.1, read.2⟩

open SemanticGit.DiffNonInterference in
/-- An impact preview is decided from the preview's shown changes alone, so two
worlds that differ only outside the disclosed scope have the same impact. -/
theorem CausalImpactPreviewNonInterference (sees : Nat → Report → Bool)
    (parents : List (List Nat)) {policy : Nat → SemanticGit.MergeAlgebra.Policy}
    {declared : List Nat} {a b : World}
    (pair : Paired declared a b) :
    impactOf sees parents (reported policy declared a) =
      impactOf sees parents (reported policy declared b) := by
  rw [reported_alike pair]

end SemanticGit.CausalMergeSoundness
