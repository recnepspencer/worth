import SemanticGit.DiffNonInterference

/-!
# Currency of original causal reads and conditional projections

proof-mirror: workspaces/worth-query/crates/worth-query-execution-query/src/domain_computation/primary_graph/application_query/managed_index/admitted_read/decision.rs:101-110 sha256:c60dde7f623d2a2be67940d348071223aae4689544c627ec6cfd6a88d6eeb981
proof-mirror: workspaces/worth-query/crates/worth-query-execution-query/src/domain_computation/primary_graph/application_contribution/producer/registry/managed_index_reads.rs:14-221 sha256:2895f2ef672fd6063f45cc451c9e844e2fddaa6b8b53bbd9d0aa073bd13dc3e0
proof-mirror: workspaces/worth-query/crates/worth-query-execution-query/src/domain_computation/primary_graph/application_contribution/producer/registry/fresh_evaluation.rs:15-66 sha256:052a171c685b9138cf8656dc43749cb8474beac5a0ce46da802d18387d55807b
proof-mirror: workspaces/worth-query/crates/worth-query-execution-query/src/domain_computation/primary_graph/application_contribution/producer/registry/fresh_evaluation.rs:113-140 sha256:3f25cf5ebd1138ccc4b51bce102bd61b7a43b8d757b7acd8f5005f04b9aef7e4
proof-mirror: workspaces/worth-query/crates/worth-query-execution-query/src/domain_computation/primary_graph/application_contribution/producer/registry/fresh_evaluation.rs:182-183 sha256:21cf0295c4ba6cd41727aeab19a6a4a1e88936e7348c12f411a7e9e7cb4da7dd
proof-mirror: workspaces/worth-query/crates/worth-query-execution-query/src/domain_computation/primary_graph/application_contribution/producer/registry/fresh_evaluation.rs:243-289 sha256:f8d78f4e0f75c768c66c20f8f185c0ca3f0b0b45ea5cba8e0e901664669c06a0
proof-mirror: workspaces/worth-query/crates/worth-query-execution-query/src/domain_computation/primary_graph/application_contribution/producer/registry/settled_upstream.rs:17-81 sha256:8e9be5b0fcbfb4bdfb99c83e33c3e849bcf543a71eaf0c907383438281e40ae7
proof-mirror: workspaces/worth-query/crates/worth-query-execution-query/src/domain_computation/primary_graph/application_contribution/coupled_publication/applied_outputs.rs:73-80 sha256:9e6833516e7adc7875b6a5474d41c60ac93fb86a8f5db6d07e625f3f316d4680
proof-mirror: workspaces/worth-query/crates/worth-query-execution-attempt/src/domain_computation/primary_graph/application_attempt/provider_binding/registration/provider_registration/candidate_read_support/verified_publication.rs:34-59 sha256:4ea1e961cad27788b1aeb8bddd095ee686e52dfe2118ebce5eb19525cdd28648
proof-mirror: workspaces/worth-query/crates/worth-query-execution-query/src/domain_computation/primary_graph/invariant_projection/operation_reader/settled_upstream.rs:17-75 sha256:8fc194c5593daffe82cd3d3fbe0745d06aab480af50a6b543e93fb9a637f322a
proof-mirror: workspaces/worth-query/crates/worth-query-execution-lineage/src/domain_computation/primary_graph/invariant_projection/operation_reader/current_output/resolution.rs:167-185 sha256:a8e9ae0a0e2f66561ea3c0e488d3148f62ea00b597b4a8ff78324ffcd4b31eb6
proof-mirror: workspaces/worth-query/crates/worth-query-execution-lineage/src/domain_computation/primary_graph/invariant_projection/operation_reader/current_output/resolution.rs:274-283 sha256:01fc1abb824bc0378c4dad612ad3bbbd60d4f8ead8eacb0e7fa9f744a0354379
proof-mirror: workspaces/worth-query/crates/worth-query-execution-query/src/domain_computation/primary_graph/application_contribution/producer/settlement_history.rs:4-10 sha256:a77b4b8ff242d4630af82798fab64d361f1131a4ac6fbe8f18cf1c85aeb2e9ac
proof-mirror: workspaces/worth-query/crates/worth-query-execution-query/src/domain_computation/primary_graph/application_contribution/producer/demand.rs:216-237 sha256:2653a0f5a7acf4ff5a7011970d21177d745db40e11becd8e718968a949e0ac7d
proof-mirror: workspaces/worth-query/crates/worth-query-execution-query/src/domain_computation/primary_graph/application_contribution/producer/demand/selection/native_selection.rs:125-130 sha256:c0264ce429c335ff1f05af069ec467a0bc1dd022357363fbec732030a023f7ae
proof-mirror: workspaces/worth-query/crates/worth-query-execution-query/src/domain_computation/primary_graph/application_contribution/producer/demand/selection/native_selection.rs:245-254 sha256:811720dc60b85ec2824ac5e005eca267ceef6fb8c154a2918d2f6185ecb3fcd6
proof-mirror: workspaces/worth-query/crates/worth-query-execution-query/src/domain_computation/primary_graph/application_contribution/producer/demand/selection/native_selection.rs:364-370 sha256:c42f9b81b84e426b9c31b3865711fb161b44c91cd764e66fcf7df0c77bb1bb27
proof-mirror: workspaces/worth-query/crates/worth-query-execution-query/src/domain_computation/primary_graph/application_contribution/coupled_publication/source_selection.rs:24-33 sha256:11806ba7a62200704bb845003eddcc482df9d203242354b7cbbdcafd6d02fe4f
proof-mirror: crates/worth-runtime-world/src/history/commit.rs:253-256 sha256:32b7241d26cf56838621c49e94a9e7f60420ae5524b48a21d30ce538b1060a2b
proof-mirror: crates/worth-merge-algebra/src/causal_recompute.rs:8-44 sha256:e56e84edfb4acde76b025ad41e6b2420a2f4e5bff25e19d2cce130dfeadedc53
proof-mirror: workspaces/worth-query/crates/worth-query-execution-attempt/src/domain_computation/primary_graph/workflow/merge/evidence.rs:202-224 sha256:700af3b93653c87e1efb8fc9da6330b9f0930f613f2a633eeab1bfccda50b8c5

proof-mirror: crates/worth-merge-algebra/src/conditional_node_merge.rs:6-74 sha256:3495bb7b3c7dd33f86036c3ab4eda85135759a95581ef48bb7aeff9e197cf549

proof-mirror: crates/worth-merge-algebra/src/causal_recompute.rs:48-239 sha256:34896ddce60829227ca8873f885f7474f3d47222ead90d4b1f99156dc8160c19

proof-mirror: workspaces/worth-query/crates/worth-query-execution/src/domain_computation/primary_graph/product_operation/branch_merge/impact.rs:65-96 sha256:66a309bd741513706e239010406b4935f44bcb8b711e493040538fd135680fa4
proof-mirror: workspaces/worth-query/crates/worth-query-execution/src/domain_computation/primary_graph/product_operation/branch_merge/impact.rs:124-167 sha256:33da2d2aceba2e673ae230d4548a5fd381b835737191342afaae75a925032fba
proof-mirror: workspaces/worth-query/crates/worth-query-execution/src/domain_computation/primary_graph/product_operation/branch_merge/impact.rs:232-298 sha256:ce0bccf6e41824e5ea3174103dea05a6e71fdab020b3f37f94b114dfb8f8ca5a
proof-mirror: workspaces/worth-query/crates/worth-query-execution/src/domain_computation/primary_graph/product_operation/branch_merge/recompute.rs:228-245 sha256:9390afb366c8792772fd67c952d12e78bc7fbb460b6a25fa4d78099451cde07c
proof-mirror: crates/worth-merge-algebra/src/causal_recompute/components.rs:10-135 sha256:05c0a53b5858780fc79306bddaec56964dd2bf752e0147a8e87c78a0d6668a97
proof-mirror: workspaces/worth-query/crates/worth-query-execution/src/domain_computation/primary_graph/product_operation/branch_merge/derived_touches.rs:132-142 sha256:6383bcc68a5f35c819419e1099dea8178032593d25e912f31bdf3ae4d1f6c508
proof-mirror: workspaces/worth-query/crates/worth-query-execution/src/domain_computation/primary_graph/product_operation/branch_merge/recompute.rs:200-202 sha256:c852324d161078981a03609aeed7fc584ab49441e9fde0cccb6157470f677f2e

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
`selectedInOrder` takes the condensed graph in Tarjan's dependency-first order.
Each condensed node represents one mutually reachable component, with a direct
change if any constituent has one. The Verus selector checks the ordered rows. `affected` (the outputs a merge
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

/-- Rust `selected_in_order` over ordered, condensed components. The production
call supplies only a valid condensation. -/
def selectedInOrder (changed : List Bool) (parents : List (List Nat)) : Option (List Bool) :=
  selectAffectedOutputs changed parents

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
    (parents : List (List Nat)) (selected : List Bool)
    (unchanged : ∀ b ∈ changed, b = false)
    (ordered : selectedInOrder changed parents = some selected) :
    ∀ b ∈ selected, b = false := by
  unfold selectedInOrder selectAffectedOutputs at ordered
  split at ordered
  · refine selectFromSelectsNothingUnchanged (changed.zip parents) [] selected
      (by simp) ?_ ordered
    intro entry he
    exact unchanged entry.1 (List.of_mem_zip he).1
  · cases ordered

/-- Rust `merge_impact`: which declared reads a merge can change. Each read sees
some of the shown changes and consumes reads; it is affected when it sees one,
or consumes an affected read. -/
def impactOf {Shown : Type} (sees : Nat → Shown → Bool) (parents : List (List Nat))
    (shown : List Shown) : Option (List Bool) :=
  selectedInOrder ((List.range parents.length).map fun read => shown.any (sees read))
    parents

/-- The two whole-product state changes have independent authored versions.
Version equality means there is no change of that kind in the disclosed draft. -/
inductive ImpactKind where
  | naming
  | workflow
deriving DecidableEq, Repr

structure ImpactVersions where
  naming : Nat
  workflow : Nat

def ImpactVersions.version (state : ImpactVersions) : ImpactKind → Nat
  | .naming => state.naming
  | .workflow => state.workflow

structure ImpactContract where
  extended : Bool
  projectsNames : Bool
  readsWorkflowSubject : Bool
  producer : Bool

def seesImpact (reads : ImpactContract) (kind : ImpactKind) : Bool :=
  if reads.extended then true else
    match kind with
    | .naming => reads.projectsNames || reads.producer
    | .workflow => reads.producer || reads.readsWorkflowSubject

def disclosedImpact (sees : ImpactContract → ImpactKind → Bool)
    (reads : ImpactContract) (target result : ImpactVersions) : List ImpactKind :=
  [ImpactKind.naming, ImpactKind.workflow].filter
    (fun kind => target.version kind != result.version kind && sees reads kind)

def declaresImpactRead (reads : ImpactContract) : ImpactKind → Prop
  | .naming => reads.projectsNames = true
  | .workflow => reads.readsWorkflowSubject = true

theorem impact_preview_sound_for_naming_and_extended_reads
    (reads : ImpactContract) (target result : ImpactVersions) (kind : ImpactKind)
    (changed : target.version kind ≠ result.version kind)
    (readsChange : reads.extended = true ∨ reads.producer = true ∨ declaresImpactRead reads kind) :
    kind ∈ disclosedImpact seesImpact reads target result := by
  have sees : seesImpact reads kind = true := by
    rcases readsChange with extended | producer | declared
    · simp [seesImpact, extended]
    · cases kind <;> simp [seesImpact, producer]
    · cases kind <;> simp_all [seesImpact, declaresImpactRead]
  cases kind <;> simp_all [disclosedImpact]

def dropsNaming (reads : ImpactContract) : ImpactKind → Bool
  | .naming => false
  | .workflow => seesImpact reads .workflow

theorem impact_preview_dropping_naming_loses_a_declared_read :
    let reads : ImpactContract := ⟨false, true, false, false⟩
    let target : ImpactVersions := ⟨0, 0⟩
    let result : ImpactVersions := ⟨1, 0⟩
    disclosedImpact seesImpact reads target result = [.naming] ∧
      disclosedImpact dropsNaming reads target result = [] := by
  decide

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
  | declaredUpstream
  | unbounded

/-- An edge and a specific payload column share their endpoint ownership. -/
def classifyRelation (fromOutput toOutput fromUpstream toUpstream : Bool) : OutputRead :=
  if (fromUpstream || toUpstream)
      && (!fromOutput || fromUpstream) && (!toOutput || toUpstream) then
    .declaredUpstream
  else if fromOutput || toOutput then .unbounded
  else .elsewhere

theorem PriorOutputRelationFieldReadIsUnbounded (toOutput toUpstream : Bool) :
    classifyRelation true toOutput false toUpstream = .unbounded := by
  simp [classifyRelation]

/-- Rust `admits_read`. -/
def admitsRead (written : Nat → Bool) : OutputRead → Bool
  | .elsewhere | .identity | .declaredUpstream => true
  | .fields whole paths => !whole && !paths.isEmpty && paths.all written
  | .unbounded => false

/-- Rust `admits_operation`: each read with the fields its own aspect is
written in. -/
def admitsOperation (reads : List (OutputRead × (Nat → Bool))) (external : Bool) : Bool :=
  !external && reads.all (fun read => admitsRead read.2 read.1)

/-- The producer's declaration distinguishes the candidate from a past output. -/
inductive ManagedReadBasis
  | authored | priorOutput | settledParent
  deriving DecidableEq

def admitsManagedRead (basis : ManagedReadBasis)
    (fresh mergeOnly authored ownOutput : Bool) : Bool :=
  match basis with
  | .authored => authored
  | .priorOutput => !fresh && !mergeOnly && ownOutput
  | .settledParent => fresh && mergeOnly && ownOutput

def admitsDecisionReads (reads : List (OutputRead × (Nat → Bool)))
    (external undeclaredIndex peerIndex : Bool) : Bool :=
  !undeclaredIndex && !peerIndex && admitsOperation reads external

theorem FreshAdmissionRefusesUndeclaredManagedReads (reads : List (OutputRead × (Nat → Bool)))
    (external undeclaredIndex peerIndex : Bool)
    (admitted : admitsDecisionReads reads external undeclaredIndex peerIndex = true) :
    undeclaredIndex = false ∧ peerIndex = false := by
  simp only [admitsDecisionReads, Bool.and_eq_true, Bool.not_eq_true'] at admitted
  exact admitted.1

theorem AuthoredIndexAdmissionRefusesGeneratedRows (fresh mergeOnly ownOutput : Bool) :
    admitsManagedRead .authored fresh mergeOnly false ownOutput = false := by
  simp [admitsManagedRead]

theorem FreshIndexAdmissionRefusesPriorOutput (mergeOnly authored ownOutput : Bool) :
    admitsManagedRead .priorOutput true mergeOnly authored ownOutput = false := by
  simp [admitsManagedRead]

theorem IncrementalAdmissionCombinesAuthoredAndPriorReads :
    admitsManagedRead .authored false false true false = true ∧
    admitsManagedRead .priorOutput false false false true = true :=
  ⟨rfl, rfl⟩

/-- An incremental or merge producer must establish this equality for its
chosen basis and delta. Commuting from either settled parent yields the same
result under the shared authored interpretation. -/
theorem SettledParentCommutationAgrees
    {State Delta Output : Type} (fresh : State → Output)
    (commute : Output → Delta → Output) (apply : State → Delta → State)
    (a b : State) (deltaA deltaB : Delta)
    (left : commute (fresh a) deltaB = fresh (apply a deltaB))
    (right : commute (fresh b) deltaA = fresh (apply b deltaA))
    (merged : apply a deltaB = apply b deltaA) :
    commute (fresh a) deltaB = commute (fresh b) deltaA := by
  rw [left, right, merged]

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

/-- One installed case selector. Its history term represents any prior-output
observation allowed by the ordinary operation. -/
structure ProducerCase where
  applicability : List Nat
  fresh : Bool
  mergeOnly : Bool
  bias : Nat

def admitsExecution (fresh : Bool) (producer : ProducerCase) : Bool :=
  if fresh then producer.fresh else !producer.mergeOnly

def selectProducer (producers : List ProducerCase) (applicability : Nat)
    (fresh : Bool) : Option ProducerCase :=
  producers.find? (fun producer =>
    producer.applicability.contains applicability && admitsExecution fresh producer)

def freshOutputFamily (producers : List ProducerCase) (supported : List Nat) : Bool :=
  supported.all (fun applicability => (selectProducer producers applicability true).isSome)

inductive SettlementRoute
  | atomic | remaining | lazy

def predatesSettlement (cutoff origin : Option Nat) : Bool :=
  match cutoff, origin with
  | none, _ => false
  | some _, none => true
  | some bound, some commit => decide (commit ≤ bound)

def needsFresh (route : SettlementRoute) (cutoff : Option Nat) (origins : List (Option Nat)) :
    Bool :=
  match route with
  | .atomic => true
  | .remaining | .lazy => cutoff.isSome && origins.all (predatesSettlement cutoff)

def producerResult (producer : ProducerCase) (authored history : Nat) : Nat :=
  authored + producer.bias + if producer.fresh then 0 else history

def dispatchedResult (producers : List ProducerCase) (applicability : Nat)
    (fresh : Bool) (authored history : Nat) : Option Nat :=
  (selectProducer producers applicability fresh).map
    (fun producer => producerResult producer authored history)

/-- Coverage must supply a runnable case, and the chosen result must depend
only on authored input. When a deferred route drops the freshness requirement,
coverage alone does not imply this result. -/
theorem CoveredSettlementDispatchIgnoresHistory
    (producers : List ProducerCase) (supported : List Nat) (applicability : Nat)
    (route : SettlementRoute) (cutoff : Nat) (origins : List (Option Nat))
    (authored : Nat) (covered : freshOutputFamily producers supported = true)
    (supportedCase : applicability ∈ supported)
    (owed : ∀ origin ∈ origins, predatesSettlement (some cutoff) origin = true) :
    ∃ result, ∀ history,
      dispatchedResult producers applicability (needsFresh route (some cutoff) origins)
        authored history = some result := by
  have routeFresh : needsFresh route (some cutoff) origins = true := by
    cases route <;> simp [needsFresh, List.all_eq_true] <;> exact owed
  have present := List.all_eq_true.mp covered applicability supportedCase
  cases found : selectProducer producers applicability true with
  | none => simp [found] at present
  | some producer =>
    have selected := List.find?_some (by simpa only [selectProducer] using found)
    have fresh : producer.fresh = true := by
      exact (Bool.and_eq_true_iff.mp selected).2
    exact ⟨authored + producer.bias + 0, fun history => by
      simp [routeFresh, dispatchedResult, found, producerResult, fresh]⟩

/-- The previous ordinary fallback admits the family and has a runnable
Preserve case, but allows that case to draw a different answer from history. -/
theorem OrdinaryFallbackMutantDependsOnHistory :
    let producers : List ProducerCase := [⟨[0], false, false, 0⟩, ⟨[0], true, true, 0⟩]
    freshOutputFamily producers [0] = true ∧
      dispatchedResult producers 0 (needsFresh .lazy (some 3) [some 2]) 7 4 = some 7 ∧
      dispatchedResult producers 0 false 7 4 ≠ dispatchedResult producers 0 false 7 9 := by
  decide

/-! ## A settlement wave of strict prerequisite instances

Installation admits the declared output kinds. Runtime requires the exact
prerequisite route and its verified roster before a decision can read an entity.
The same family may supply two different instances. A node cannot read its own
pre-settlement publication. -/

inductive UpstreamCustody where
  | unavailable
  | settledEarlier
  | verifiedClean
deriving DecidableEq

def admitsUpstreamEntity (declared sameInstance member : Bool) : UpstreamCustody → Bool
  | .unavailable => false
  | .settledEarlier | .verifiedClean => declared && !sameInstance && member

theorem UpstreamAdmissionRequiresInstanceCustody
    (declared sameInstance member : Bool) (custody : UpstreamCustody)
    (admitted : admitsUpstreamEntity declared sameInstance member custody = true) :
    declared = true ∧ sameInstance = false ∧ member = true ∧
      (custody = .settledEarlier ∨ custody = .verifiedClean) := by
  cases custody <;> simp_all [admitsUpstreamEntity, Bool.and_eq_true]

/-- A kind-only admission would accept a sibling's stale entity or even
the deciding instance itself. Neither belongs to this prerequisite's custody. -/
theorem KindOnlyAdmissionLeaksOtherInstances :
    admitsUpstreamEntity true false true .settledEarlier = true ∧
    admitsUpstreamEntity true false false .settledEarlier = false ∧
    admitsUpstreamEntity true true true .verifiedClean = false ∧
    admitsUpstreamEntity true false true .unavailable = false := by
  decide

section Dag

variable {Node Authored Output : Type} {depends : Node → Node → Prop}

/-- Canonical evaluation can consult only strict predecessors. The edge
relation is well founded, as with a finite DAG ordered by dependency. -/
def freshDagValue (wf : WellFounded depends)
    (evaluate : (v : Node) → Authored → ((u : Node) → depends u v → Output) → Output)
    (merged : Authored) : Node → Output :=
  wf.fix fun v earlier => evaluate v merged earlier

/-- At a retained node, clean verification equates both the authored image
and the strict predecessor image to the staged merge. A recomputed node
directly uses those images. Each published value therefore equals the
unique canonical evaluation, independent of history and the order of
incomparable nodes. -/
theorem MergedDerivedDagEqualsFreshEval (wf : WellFounded depends)
    (evaluate : (v : Node) → Authored → ((u : Node) → depends u v → Output) → Output)
    (merged : Authored) (settled : Node → Output)
    (observedAuthored : Node → Authored)
    (observedParents : (v u : Node) → depends u v → Output)
    (retained : Node → Output) (current : Node → Currentness)
    (fromEvaluation : ∀ v, retained v = evaluate v (observedAuthored v) (observedParents v))
    (cleanAuthored : ∀ v, moved (current v) = false → observedAuthored v = merged)
    (cleanParents : ∀ v, moved (current v) = false →
      ∀ u h, observedParents v u h = settled u)
    (published : ∀ v, settled v =
      if moved (current v) then evaluate v merged (fun u _ => settled u) else retained v) :
    ∀ v, settled v = freshDagValue wf evaluate merged v := by
  intro v
  induction v using wf.induction with
  | h v ih =>
    have localValue : settled v = evaluate v merged (fun u _ => settled u) := by
      rw [published v]
      split
      · rfl
      · rename_i kept
        have clean : moved (current v) = false := Bool.eq_false_iff.mpr kept
        rw [fromEvaluation, cleanAuthored v clean]
        congr 1
        funext u h
        exact cleanParents v clean u h
    rw [localValue, freshDagValue, WellFounded.fix_eq]
    congr 1
    funext u h
    exact ih u h

end Dag

end SemanticGit.CausalMergeSoundness
