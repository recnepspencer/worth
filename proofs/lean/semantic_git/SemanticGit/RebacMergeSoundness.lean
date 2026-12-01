import SemanticGit.DiffNonInterference
import RebacPredicates

/-!
# What a principal's reach admits of a diff, a preview and a merge (Inv 17)

proof-mirror: crates/worth-merge-algebra/src/rebac_merge_gate.rs:30-56 sha256:3cf97a61f529b5d5b11ecd5860ca61fae80e24ba2fce1d790cc81166b49e483b
proof-mirror: crates/worth-merge-algebra/src/rebac_merge_gate.rs:58-99 sha256:1eb095131cb2aff14b156af6ac16a2ae4377c85306b39a854618fc25bbdf6a3d
proof-mirror: crates/worth-merge-algebra/src/rebac_merge_gate.rs:101-127 sha256:14005e13de48720447d42c9356ae44504efe28473e10dd593679bfe038cd9468
proof-mirror: workspaces/worth-query/crates/worth-query-execution/src/domain_computation/primary_graph/product_operation/branch_merge/subject_reach.rs:93-98 sha256:7086370542ce9cdb2bce895b5377ebcd13041139cf986b189bac01756928c1d4
proof-mirror: workspaces/worth-query/crates/worth-query-execution/src/domain_computation/primary_graph/product_operation/branch_merge/subject_reach.rs:105-111 sha256:ec4227d29ca6a869f5babbd96cb9a87973d85e7b6e6d4df54b0f4f115b5295d1
proof-mirror: workspaces/worth-query/crates/worth-query-execution/src/domain_computation/primary_graph/product_operation/branch_merge/disclosure.rs:186-264 sha256:4b6ff1af2854b166522e960e8f66e0be38fd2dfe6a106f1c377dc13cf9e6ac14
proof-mirror: workspaces/worth-query/crates/worth-query-execution/src/domain_computation/primary_graph/product_operation/branch_merge/records.rs:114-129 sha256:84eb1e13a33a10e424a5d7529fd950fbfafd4bef5a5ea8d9b36d5ef9462a0583
proof-mirror: workspaces/worth-query/crates/worth-query-execution/src/domain_computation/primary_graph/product_operation/branch_merge/records.rs:131-149 sha256:90f3e1806f8eeb6934daffb95192d0f480528aafef7643aa90b461e9424a7619
proof-mirror: workspaces/worth-query/crates/worth-query-execution/src/domain_computation/primary_graph/product_operation/branch_merge/regions.rs:130-172 sha256:d7dd91f37f3bb1c9c649dddc582311ba24b80b521b5e83e9ea71dc29bf5f9c6a
proof-mirror: workspaces/worth-query/crates/worth-query-host/src/application_home/branch_catalog/reach.rs:93-105 sha256:53d919bbc205b53a962ba5f167ba15dbf009c2ab52e9b9c08caadd13debb87d2
proof-mirror: workspaces/worth-query/crates/worth-query-host/src/application_home/branch_catalog/reach.rs:119-132 sha256:ef0697cf4aecd7ab5e62933aa327666ac0212c7320df62f1924d07a7effae429
proof-mirror: workspaces/worth-query/crates/worth-query-host/src/application_home/branch_catalog/reach.rs:136-146 sha256:83b7293d82a03028c45f17257ef430ee443309c53f42d18d5d400dfd644ed2b4
proof-mirror: workspaces/worth-query/crates/worth-query-execution-attempt/src/domain_computation/primary_graph/workflow/merge/evidence.rs:199-250 sha256:d51d8090d3b8ff3e753421cb331f5c583b1189004df742e063ac46136d0e40c8
proof-mirror: workspaces/worth-query/crates/worth-query-execution/src/domain_computation/primary_graph/product_operation/branch_merge/workflows.rs:187-221 sha256:dcbf6dc4430e4487ad986085e363200386c40995a8d57e41e054a2a907e88f99

Composes the ReBAC lowering of `specs/lean/rebac_predicates/RebacPredicates.lean`
with `DiffNonInterference`. A scoped diff or preview shows a principal that may not
read branches the declared subjects of the records it reaches; the host asks reach
of each touched record on the serving branch, and `Projection::Within` withholds
the rest before any draft is made (`records.rs`, `regions.rs`). A merge, approval or
promotion by a principal without the merge ability stands on reach over every record
the source touched.

* `rebac_scoped_diff_non_interference`, `rebac_scoped_preview_non_interference`
  (`RebacScopedDiffNonInterference`): two worlds alike in every declared subject of a
  reached record give one transcript, whatever the unreached ones hold.
* `rebac_path_scoped_diff_non_interference`: the same, where reach is the program's
  authored ReBAC path lowered by `RebacPredicates`, so worlds need agree only where
  the authored conditions hold.
* `rebac_scoped_merge_reach_sound` (`RebacScopedMergeReachSound`): a merge stands on
  reach exactly when no touched record is uncovered and every covered one is reached;
  `out_of_reach_write_refused`: one unreached touched record refuses it.
* `unreached_subjects_exact`: the withheld positions are exactly the unreached ones.
* `concurrent_grant_revocation_conflicts` (`ConcurrentGrantRevocationConflicts`): a
  grant an approval rests on that the other side revoked or changed since a base is a
  `RebacGrantStale` conflict, never a silent landing.
* `skipped_reach_filter_leaks` (M14): showing the declared subjects without the reach
  filter tells apart two worlds alike in everything reached.
-/
namespace SemanticGit.RebacMergeSoundness

open SemanticGit.DiffNonInterference SemanticGit.MergeAlgebra

/-! ## Reach over a merge -/

/-- Rust `check_subject_reach`. -/
def checkSubjectReach (reached : List Bool) : Bool := reached.all (· == true)

theorem check_subject_reach_iff (reached : List Bool) :
    checkSubjectReach reached = true ↔ ∀ b ∈ reached, b = true := by
  simp [checkSubjectReach]

/-- Rust `WorthQueryTouchedSubjects::within_reach`: one verdict per covered record,
and every record no reach covers unreached. -/
def withinReach (verdicts : List Bool) (uncovered : Nat) : Bool :=
  checkSubjectReach (verdicts ++ List.replicate uncovered false)

/-- `RebacScopedMergeReachSound`. -/
theorem rebac_scoped_merge_reach_sound (touched : List Nat) (reached : Nat → Bool)
    (uncovered : Nat) :
    withinReach (touched.map reached) uncovered = true ↔
      uncovered = 0 ∧ ∀ s ∈ touched, reached s = true := by
  unfold withinReach
  rw [check_subject_reach_iff]
  constructor
  · intro h
    refine ⟨?_, fun s hs => h _ (List.mem_append_left _ (List.mem_map_of_mem hs))⟩
    cases uncovered with
    | zero => rfl
    | succ n =>
      have := h false (List.mem_append_right _ (by simp))
      cases this
  · rintro ⟨rfl, hall⟩ b hb
    simp only [List.replicate_zero, List.append_nil, List.mem_map] at hb
    obtain ⟨s, hs, rfl⟩ := hb
    exact hall s hs

/-- An out-of-reach write is refused. -/
theorem out_of_reach_write_refused {touched : List Nat} {reached : Nat → Bool} {s : Nat}
    (uncovered : Nat) (hs : s ∈ touched) (out : reached s = false) :
    withinReach (touched.map reached) uncovered = false := by
  cases h : withinReach (touched.map reached) uncovered with
  | false => rfl
  | true =>
    have := ((rebac_scoped_merge_reach_sound touched reached uncovered).mp h).2 s hs
    rw [out] at this
    cases this

/-- Rust `unreached_subjects`: the positions of every unreached record, in order. -/
def unreachedSubjects (reached : List Bool) : List Nat :=
  (List.range reached.length).filter fun i => reached[i]? == some false

theorem unreached_subjects_exact (reached : List Bool) (i : Nat) :
    i ∈ unreachedSubjects reached ↔ reached[i]? = some false := by
  unfold unreachedSubjects
  rw [List.mem_filter, List.mem_range]
  constructor
  · rintro ⟨_, h⟩
    simpa using h
  · intro h
    refine ⟨?_, by simp [h]⟩
    exact (List.getElem?_eq_some_iff.mp h).1

/-! ## Reach over a scoped diff or preview -/

/-- Rust `Projection::Within { declared, withheld }`, as the subjects it shows: the
declared subjects of reached records. -/
def shownWithin (declared : List Nat) (reached : Nat → Bool) : List Nat :=
  declared.filter reached

/-- A scoped diff within reach: the gate is the declared scope's alone, and reads no
record; the projection is the declared subjects of reached records. -/
def reachDiffTranscript (declared granted : List Nat) (reached : Nat → Bool)
    (asked : List (Nat × Nat)) (w : World) : DiffTranscript :=
  match checkPredeclared declared granted with
  | .insufficient => ⟨true, []⟩
  | .admitted =>
    ⟨false, asked.map fun (start, limit) => page (diff (shownWithin declared reached) w) start limit⟩

/-- A scoped preview within reach. -/
def reachPreviewTranscript (static : Option StaticRefusal) (policy : Nat → Policy)
    (declared granted : List Nat) (reached : Nat → Bool) (w : World) : PreviewTranscript :=
  match checkPredeclared declared granted, static with
  | .insufficient, _ => .refused
  | .admitted, some cause => .refusedStatically cause
  | .admitted, none => preview policy (shownWithin declared reached) w

theorem shown_within_alike {declared : List Nat} {ra rb : Nat → Bool}
    (hreach : ∀ s ∈ declared, ra s = rb s) :
    shownWithin declared ra = shownWithin declared rb :=
  List.filter_congr hreach

/-- `RebacScopedDiffNonInterference` of a diff. Reach is asked of the serving branch,
so it agrees on the declared subjects of both worlds. -/
theorem rebac_scoped_diff_non_interference {declared granted : List Nat}
    {asked : List (Nat × Nat)} {ra rb : Nat → Bool} {a b : World}
    (hreach : ∀ s ∈ declared, ra s = rb s) (pair : Paired (shownWithin declared ra) a b) :
    reachDiffTranscript declared granted ra asked a =
      reachDiffTranscript declared granted rb asked b := by
  unfold reachDiffTranscript
  rw [← shown_within_alike hreach, diff_alike pair]

/-- `RebacScopedDiffNonInterference` of a preview, its answer included. -/
theorem rebac_scoped_preview_non_interference {policy : Nat → Policy}
    {declared granted : List Nat} (static : Option StaticRefusal) {ra rb : Nat → Bool}
    {a b : World} (hreach : ∀ s ∈ declared, ra s = rb s)
    (pair : Paired (shownWithin declared ra) a b) (soundA : a.Sound) (soundB : b.Sound) :
    reachPreviewTranscript static policy declared granted ra a =
      reachPreviewTranscript static policy declared granted rb b := by
  unfold reachPreviewTranscript
  rw [← shown_within_alike hreach, preview_classifies soundA, preview_classifies soundB,
    reported_alike pair, shown_empty_alike pair.source]

/-! ## Reach is the program's authored ReBAC path -/

open RebacPredicates in
/-- One record's reach: some installed path of the program's policy, lowered from the
authored conditions over the facts observed for it, admits. -/
def pathReach (conds : Nat → List (Cond × Option Val)) (s : Nat) : Bool :=
  (expand ((conds s).map alternatives)).any fun path =>
    path.all fun a => kmatch a.1.1 a.2 a.1.2

open RebacPredicates in
/-- Reach means what the program authored. -/
theorem path_reach_iff_authored (conds : Nat → List (Cond × Option Val)) (s : Nat) :
    pathReach conds s = true ↔ ∀ co ∈ conds s, holds co.1 co.2 = true := by
  unfold pathReach
  rw [List.any_eq_true]
  simp only [List.all_eq_true]
  exact lowered_path_sound (conds s)

open RebacPredicates in
/-- `RebacScopedDiffNonInterference` with reach the authored path: worlds whose
observed authorization facts agree on the declared subjects, and that are alike in
every declared subject whose authored conditions hold, give one transcript. -/
theorem rebac_path_scoped_diff_non_interference {declared granted : List Nat}
    {asked : List (Nat × Nat)} {ca cb : Nat → List (Cond × Option Val)} {a b : World}
    (facts : ∀ s ∈ declared, ca s = cb s)
    (pair : Paired (declared.filter fun s => decide (∀ co ∈ ca s, holds co.1 co.2 = true)) a b) :
    reachDiffTranscript declared granted (pathReach ca) asked a =
      reachDiffTranscript declared granted (pathReach cb) asked b := by
  have same : (declared.filter fun s => decide (∀ co ∈ ca s, holds co.1 co.2 = true)) =
      shownWithin declared (pathReach ca) := by
    refine List.filter_congr fun s _ => ?_
    rw [Bool.eq_iff_iff, decide_eq_true_iff, path_reach_iff_authored]
  rw [same] at pair
  exact rebac_scoped_diff_non_interference
    (fun s hs => by simp only [pathReach, facts s hs]) pair

/-! ## A grant an approval rests on -/

/-- Rust `WorkflowEvidenceCause`, as far as authority goes. -/
inductive Cause where
  | approverChanged
  | grantChanged
  | approvedRecordRemoved
  | readChanged
deriving DecidableEq, Repr

/-- Rust `WorthQueryConflictKind`, as far as evidence goes. -/
inductive Kind where
  | workflowEvidenceStale
  | rebacGrantStale
deriving DecidableEq, Repr

/-- Rust `DraftWorkflows::stale`. -/
def kindOf : Cause → Kind
  | .grantChanged => .rebacGrantStale
  | _ => .workflowEvidenceStale

/-- Rust `detect_grant_mutation`: stale where the other side holds the grant
otherwise than some base did. -/
def detectGrantMutation (keptSince : List Bool) : Bool := keptSince.any (· == false)

/-- `ConcurrentGrantRevocationConflicts`: a grant some base held otherwise than the
other side now does, revoked or changed, is a `RebacGrantStale` conflict. -/
theorem concurrent_grant_revocation_conflicts {α : Type} [DecidableEq α]
    (atBases : List (Option α)) (now : Option α)
    (moved : ∃ before ∈ atBases, before ≠ now) :
    detectGrantMutation (atBases.map fun before => decide (before = now)) = true ∧
      kindOf .grantChanged = .rebacGrantStale := by
  refine ⟨?_, rfl⟩
  obtain ⟨before, hb, hne⟩ := moved
  unfold detectGrantMutation
  rw [List.any_eq_true]
  exact ⟨_, List.mem_map_of_mem hb, by simp [hne]⟩

/-- A grant every base held as the other side holds it stands. -/
theorem standing_grant_never_conflicts {α : Type} [DecidableEq α]
    (atBases : List (Option α)) (now : Option α) (kept : ∀ before ∈ atBases, before = now) :
    detectGrantMutation (atBases.map fun before => decide (before = now)) = false := by
  unfold detectGrantMutation
  rw [Bool.eq_false_iff, ne_eq, List.any_eq_true]
  rintro ⟨b, hb, hfalse⟩
  obtain ⟨before, hbefore, rfl⟩ := List.mem_map.mp hb
  simp [kept before hbefore] at hfalse

/-! ## M14 -/

/-- Two worlds alike in everything reached but one unreached declared subject. -/
def reachedOnly : World := ⟨fun _ => field 0 0, [], [], false⟩
def unreachedEdit : World := ⟨fun s => if s = 1 then field 0 7 else field 0 0, [], [1], false⟩

/-- M14: the declared subjects shown without the reach filter tell the worlds apart,
while the filtered transcripts are one. -/
theorem skipped_reach_filter_leaks :
    reachDiffTranscript [0, 1] [0, 1] (fun s => s == 0) [(0, 4)] reachedOnly =
        reachDiffTranscript [0, 1] [0, 1] (fun s => s == 0) [(0, 4)] unreachedEdit ∧
      diffTranscript [0, 1] [0, 1] [(0, 4)] reachedOnly ≠
        diffTranscript [0, 1] [0, 1] [(0, 4)] unreachedEdit := by
  decide

end SemanticGit.RebacMergeSoundness
