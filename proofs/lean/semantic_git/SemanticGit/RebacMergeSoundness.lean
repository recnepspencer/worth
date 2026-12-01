import SemanticGit.DiffNonInterference.DisclosureWitnesses
import RebacPredicates

/-!
# What a principal's reach admits of a diff, a preview and a merge (Inv 17)

proof-mirror: crates/worth-merge-algebra/src/rebac_merge_gate.rs:30-56 sha256:3cf97a61f529b5d5b11ecd5860ca61fae80e24ba2fce1d790cc81166b49e483b
proof-mirror: crates/worth-merge-algebra/src/rebac_merge_gate.rs:58-99 sha256:1eb095131cb2aff14b156af6ac16a2ae4377c85306b39a854618fc25bbdf6a3d
proof-mirror: crates/worth-merge-algebra/src/rebac_merge_gate.rs:101-127 sha256:14005e13de48720447d42c9356ae44504efe28473e10dd593679bfe038cd9468
proof-mirror: workspaces/worth-query/crates/worth-query-execution/src/domain_computation/primary_graph/product_operation/branch_merge/subject_reach.rs:104-109 sha256:7086370542ce9cdb2bce895b5377ebcd13041139cf986b189bac01756928c1d4
proof-mirror: workspaces/worth-query/crates/worth-query-execution/src/domain_computation/primary_graph/product_operation/branch_merge/subject_reach.rs:118-130 sha256:148b72f2b210f74db084296f62c13470530591a58fd225741a978bf7cb5e1b36
proof-mirror: workspaces/worth-query/crates/worth-query-execution/src/domain_computation/primary_graph/product_operation/branch_merge/disclosure.rs:194-281 sha256:9b8abdf4efca9a044d27dcf205b6d0265c2e846d78deeebb781d7951c878e517
proof-mirror: workspaces/worth-query/crates/worth-query-execution/src/domain_computation/primary_graph/product_operation/branch_merge/records.rs:118-134 sha256:d5d957bffdb8c576086feb610fd675f51fed4fc15beb635fe055acfabbe7888a
proof-mirror: workspaces/worth-query/crates/worth-query-execution/src/domain_computation/primary_graph/product_operation/branch_merge/records.rs:136-180 sha256:45db954eab70fd3fd49812bce50b1fbc41b6839f919b9b471292940f6190708d
proof-mirror: workspaces/worth-query/crates/worth-query-execution/src/domain_computation/primary_graph/product_operation/branch_merge/subject_reach/covered.rs:38-123 sha256:3f5ecd9de55eb01f4c1debec2bf56ca0842ca080720f266b6464386cbfb8bd10
proof-mirror: workspaces/worth-query/crates/worth-query-execution/src/domain_computation/primary_graph/product_operation/branch_merge/regions.rs:134-173 sha256:c33d3f643c98aff320ffad96a98bf6417dc3ca60f52eacd5b7205c15c23b8caf
proof-mirror: workspaces/worth-query/crates/worth-query-host/src/application_home/branch_catalog/reach.rs:96-112 sha256:3adf240219d305a859fee27959bed6643dff4ee5d40c82bdded8cb2d5e353999
proof-mirror: workspaces/worth-query/crates/worth-query-host/src/application_home/branch_catalog/reach.rs:126-139 sha256:ef0697cf4aecd7ab5e62933aa327666ac0212c7320df62f1924d07a7effae429
proof-mirror: workspaces/worth-query/crates/worth-query-host/src/application_home/branch_catalog/reach.rs:143-154 sha256:3ce8219f96ec3d423fe4ce303e935aa4b28c7d11a6e3c6e48503e0ecfdc283c3
proof-mirror: workspaces/worth-query/crates/worth-query-execution-attempt/src/domain_computation/primary_graph/workflow/merge/evidence.rs:199-250 sha256:d51d8090d3b8ff3e753421cb331f5c583b1189004df742e063ac46136d0e40c8
proof-mirror: workspaces/worth-query/crates/worth-query-execution/src/domain_computation/primary_graph/product_operation/branch_merge/workflows.rs:187-221 sha256:8c6b7158b33a13db841d35432255aad081f1a905b8962901f1878566c19f2895
proof-mirror: crates/worth-merge-algebra/src/rebac_merge_gate.rs:129-145 sha256:f724db378e4b14c2836b6dd680d268c16af59644347cff2b9400ffe70ac9b40b
proof-mirror: workspaces/worth-query/crates/worth-query-execution/src/domain_computation/primary_graph/product_operation/branch_merge/emergency_elevation.rs:34-101 sha256:5ba74578a54e082646fece7db8d2f820d574b56d690e126c9f338718680ed842
proof-mirror: workspaces/worth-query/crates/worth-query-execution/src/domain_computation/primary_graph/product_operation/branch_merge/emergency_elevation.rs:139-160 sha256:c6027af2875aed6155d08ffe5cbde32eadc1a814e2e1a159202a84f2a5448972
proof-mirror: workspaces/worth-query/crates/worth-query-execution/src/domain_computation/primary_graph/product_operation/branch_merge/records.rs:182-213 sha256:ce476af08f0bea428fc2e8f263c9ca1ebf7f2d7a456388343da4c0ac186889b5
proof-mirror: workspaces/worth-query/crates/worth-query-execution/src/domain_computation/primary_graph/product_operation/branch_merge/regions.rs:313-347 sha256:0c7bec9594bdf686baae87880f1a52f878dc8398b3cc24c029008c7240e7f864
proof-mirror: workspaces/worth-query/crates/worth-query-execution/src/domain_computation/primary_graph/product_operation/branch_merge/draft.rs:213-216 sha256:9303223aba275da0e38374c0c3ad33fd0e7c8c9025b898da859795e0f871b7f0
proof-mirror: workspaces/worth-query/crates/worth-query-execution/src/domain_computation/primary_graph/product_operation/branch_merge/commit_patch.rs:161-165 sha256:ce3c38f948cdb7d24a84a1e3802fd856f067542301aa46b0a08c93eb37d247c8
proof-mirror: workspaces/worth-query/crates/worth-query-execution/src/domain_computation/primary_graph/product_operation/branches/expected_source/adoption.rs:212-214 sha256:f0804ba9d5ff3ed32e45ca20428a02606ec2df5cc09c5c33cf3fa79e77dafd3f

Composes the ReBAC lowering of `specs/lean/rebac_predicates/RebacPredicates.lean`
with `DiffNonInterference`. A scoped diff or preview shows a principal that may not
read branches the declared subjects of the records it reaches; the host asks reach
of each touched record, under every key any side holds it by, on the serving
branch, and `Projection::Within` shows of a covered kind only the records so
reached, before any draft is made (`records.rs`, `regions.rs`). A merge, approval or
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
* `unallowed_covered_never_shown`: the projection is an allowlist for covered kinds,
  so a record of one that was not allowed, touched or not, is never shown.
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

/-- Rust `ReachAllowed`: of a kind a reach covers, a subject is shown only where its
record is allowed (touched, keyed and reached under every key it is held by); of
any other kind, as the declared scope grants it. -/
def allowedBy (covered allowed : Nat → Bool) (s : Nat) : Bool := !covered s || allowed s

/-- Fail closed: a subject of a covered kind whose record is not allowed is never
shown, whether or not any commit touched it. -/
theorem unallowed_covered_never_shown {declared : List Nat} {covered allowed : Nat → Bool}
    {s : Nat} (hc : covered s = true) (ha : allowed s = false) :
    s ∉ shownWithin declared (allowedBy covered allowed) := by
  simp [shownWithin, allowedBy, hc, ha]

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

/-!
# Emergency elevation transfer

proof-mirror: crates/worth-merge-algebra/src/rebac_merge_gate.rs:129-145 sha256:f724db378e4b14c2836b6dd680d268c16af59644347cff2b9400ffe70ac9b40b
proof-mirror: workspaces/worth-query/crates/worth-query-execution/src/domain_computation/primary_graph/product_operation/branch_merge/emergency_elevation.rs:34-101 sha256:5ba74578a54e082646fece7db8d2f820d574b56d690e126c9f338718680ed842
proof-mirror: workspaces/worth-query/crates/worth-query-execution/src/domain_computation/primary_graph/product_operation/branch_merge/emergency_elevation.rs:139-160 sha256:c6027af2875aed6155d08ffe5cbde32eadc1a814e2e1a159202a84f2a5448972
proof-mirror: workspaces/worth-query/crates/worth-query-execution/src/domain_computation/primary_graph/product_operation/branch_merge/records.rs:182-213 sha256:ce476af08f0bea428fc2e8f263c9ca1ebf7f2d7a456388343da4c0ac186889b5
proof-mirror: workspaces/worth-query/crates/worth-query-execution/src/domain_computation/primary_graph/product_operation/branch_merge/regions.rs:313-347 sha256:0c7bec9594bdf686baae87880f1a52f878dc8398b3cc24c029008c7240e7f864
proof-mirror: workspaces/worth-query/crates/worth-query-execution/src/domain_computation/primary_graph/product_operation/branch_merge/draft.rs:213-216 sha256:9303223aba275da0e38374c0c3ad33fd0e7c8c9025b898da859795e0f871b7f0
proof-mirror: workspaces/worth-query/crates/worth-query-execution/src/domain_computation/primary_graph/product_operation/branch_merge/commit_patch.rs:161-165 sha256:ce3c38f948cdb7d24a84a1e3802fd856f067542301aa46b0a08c93eb37d247c8
proof-mirror: workspaces/worth-query/crates/worth-query-execution/src/domain_computation/primary_graph/product_operation/branches/expected_source/adoption.rs:212-214 sha256:f0804ba9d5ff3ed32e45ca20428a02606ec2df5cc09c5c33cf3fa79e77dafd3f

This models classification of a touched record with its installed kind and
review-type evidence. For a shared review link the runtime obtains that
evidence from the review endpoint. Histories contribute evidence at both
ends of each retained edge, so a review that changes type cannot be laundered
by a later edit. The theorem proves refusal preserves the target for any
incoming list of classified touches. Exact reads, endpoint selection, scope
projection and the connection to publication are runtime obligations.
-/
namespace SemanticGit.RebacMergeSoundness

structure RecordEvidence where
  elevationKind : Bool
  reviewKind : Bool
  matchesReviewType : Bool
  deriving Repr

def carriesElevation (record : RecordEvidence) : Bool :=
  record.elevationKind || (record.reviewKind && record.matchesReviewType)

def rejectEmergencyElevation (carriesElevation : Bool) : Bool := carriesElevation

def edgeCarriesElevation (edge : RecordEvidence × RecordEvidence) : Bool :=
  carriesElevation edge.1 || carriesElevation edge.2

def transfer (target incoming : List (RecordEvidence × RecordEvidence)) :
    List (RecordEvidence × RecordEvidence) :=
  if rejectEmergencyElevation (incoming.any edgeCarriesElevation) then target
  else target ++ incoming

theorem EmergencyElevationNeverPersists
    (target incoming : List (RecordEvidence × RecordEvidence))
    (edge : RecordEvidence × RecordEvidence)
    (retained : edge ∈ incoming)
    (emergency : edgeCarriesElevation edge = true) :
    transfer target incoming = target := by
  have carries : incoming.any edgeCarriesElevation = true := by
    induction retained with
    | head rest =>
      change (edgeCarriesElevation edge || rest.any edgeCarriesElevation) = true
      rw [emergency]
      rfl
    | tail first _ ih =>
      change (edgeCarriesElevation first || _) = true
      cases edgeCarriesElevation first
      · exact ih
      · rfl
  unfold transfer rejectEmergencyElevation
  rw [carries]
  exact ite_eq_left rfl

end SemanticGit.RebacMergeSoundness
