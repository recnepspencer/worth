/-!
# Evidence is as sound after a merge as where it was collected
(`WorkflowMergePreservesEvidenceSoundness`)



proof-mirror: crates/worth-merge-algebra/src/workflow.rs:10-22 sha256:882f9460e59b7d0b22464bdd16ac669dde9463f0f8df99fc2fcbc63bdb7f08e2
proof-mirror: crates/worth-merge-algebra/src/workflow.rs:25-32 sha256:bb6b015c6d9e222f0ef1b969e405adc141fc34e5521b78ebb64d44dac2ce83be
proof-mirror: crates/worth-merge-algebra/src/workflow.rs:38-55 sha256:9ab46b45cd4a79c54aef15fe08aa00ad8659ee89139b363281ad8f7f3967b193
proof-mirror: crates/worth-merge-algebra/src/workflow.rs:77-86 sha256:0f443a315ec008fee091218bdb7d20fb2594f5bb8d475568b158cca97d623dd9
proof-mirror: workspaces/worth-query/crates/worth-query-execution-attempt/src/domain_computation/primary_graph/workflow/merge/evidence.rs:181-200 sha256:47ac5039f08871ff4c9c116acc9b712930dc8fb51498850630bb4c55aaee6504
proof-mirror: workspaces/worth-query/crates/worth-query-execution-attempt/src/domain_computation/primary_graph/workflow/merge/evidence.rs:124-154 sha256:c11bf9d0907c610880fdc9b31675c95c5e284c3e30f2f20272c7d255ca060238
proof-mirror: workspaces/worth-query/crates/worth-query-execution-attempt/src/domain_computation/primary_graph/workflow/merge/evidence/read.rs:136-170 sha256:01f049e616e42470048498efa9442621d6df41a59875b38f77a912052c940c2f
proof-mirror: workspaces/worth-query/crates/worth-query-execution-attempt/src/domain_computation/primary_graph/workflow/merge/evidence/read.rs:173-191 sha256:c434472ee9d8ebfb37a4491ce35bdbcb3e4e679a0637b5474e0a73fecdff8017
proof-mirror: workspaces/worth-query/crates/worth-query-execution-attempt/src/domain_computation/primary_graph/workflow/merge/evidence/read.rs:194-201 sha256:b1513851b41497e21a44a43dd5455e76f57b413d91524ee3c6781c9fc60c7f18
proof-mirror: workspaces/worth-query/crates/worth-query-execution-attempt/src/domain_computation/primary_graph/workflow/merge/instance.rs:179-199 sha256:709a5985629369e5ba1bae013146635a9b4597bdacf73ae3ff82fb73f30e05af
proof-mirror: workspaces/worth-query/crates/worth-query-execution-attempt/src/domain_computation/primary_graph/workflow/merge/instance.rs:204-214 sha256:9fab3984d84b97055157490652a7f72bd598ed62febec05347604b517e4df37b
proof-mirror: workspaces/worth-query/crates/worth-query-execution-attempt/src/domain_computation/primary_graph/workflow/merge/participant.rs:154-200 sha256:ec3923ca234f1ef4b29cda0c7ee82728d26ba744e3f30b097d12fcd8d08b1211
proof-mirror: workspaces/worth-query/crates/worth-query-execution-attempt/src/domain_computation/primary_graph/workflow/merge/participant.rs:237-275 sha256:b310c88c378ed07aa31a63a938bdc581e0b3ff77eff5223bea7b981f5410f8ef
proof-mirror: workspaces/worth-query/crates/worth-query-execution-attempt/src/domain_computation/primary_graph/workflow/merge/participant.rs:278-297 sha256:c871c8f55a0040176ebd1c37da58c49be292a26fc65d94e5c44dbe6fa18b5e28
proof-mirror: workspaces/worth-query/crates/worth-query-execution-attempt/src/domain_computation/primary_graph/workflow/merge/participant.rs:301-316 sha256:e9fc9a5fd211cf712adf8b1de80eb9ec14716035ec3f162c51571881cabe2c62
proof-mirror: workspaces/worth-query/crates/worth-query-execution-attempt/src/domain_computation/primary_graph/workflow/merge/participant.rs:318-342 sha256:2d8dc3619a65fbbe4ace2e354765679d6d5b9941d1796b5d88a367c6fc76ecbe
proof-mirror: workspaces/worth-query/crates/worth-query-execution-attempt/src/domain_computation/primary_graph/workflow/merge/participant.rs:353-376 sha256:5921ad33dd9fed4b0512b34f95ab3ae583a1f935471be9fd00b9adbb615d01a9
proof-mirror: workspaces/worth-query/crates/worth-query-execution-attempt/src/domain_computation/primary_graph/workflow/merge/participant.rs:380-386 sha256:d9f68376a69b9931b20a5d139c7f4b063943650ff483d470cf87f95f31dbe1e1
proof-mirror: crates/worth-merge-algebra/src/workflow.rs:103-115 sha256:242aa8bb60f08e831d2d907c6e95a241d141cb573972edaf901a7e0a14be7be1

Models the workflow verdict kernel (`crates/worth-merge-algebra/src/workflow.rs`) and
its revision-based fallback over facts evidence read and instances a merge carries
whole. Exact authored field images use the value comparison in `CausalMergeSoundness`
when the original observation is available. A fallback fact is a revision and what
a merge would write it with. `view` is
what the fact is of that: all of it, or of a presence whether it is there. Evidence
stands where the fact is at the revision it read. A merge leaves a fact as the target
has it, takes the source's, or puts it together from both. What it writes of a written
fact is at a revision no evidence read; a presence is its own revision.

* `workflow_merge_preserves_evidence_soundness`: no evidence stands after a merge that
  did not stand where it was collected, presences included. What a merge carries with
  an approval of a written fact reads exactly what the merged records hold, and an
  approval of the target's own that stood stands.
* `unchanged_side_is_not_stale`: a side that holds what a base does, at whatever
  revision, makes no evidence that stands stale.
* `carried_approval_is_performed`: no carried instance that runs on the target waits
  for the operation of an approval.
* `merge_takes_one_history`: a merged instance is one side's, never put together.
* `carry_keeps_places_single`: a carried instance takes no place another holds, where
  one whose end the merge carries holds none.
* `divergent_histories_conflict`, `stale_evidence_conflicts`: each conflict is found.
* `unchecked_evidence_is_unsound`, `unchecked_place_is_shared`,
  `restamped_evidence_rises`, `unchecked_presence_rises`, `revisions_compared_are_stale`:
  without each rule the law is lost.
-/
namespace SemanticGit.WorkflowMerge

/-- Rust `WorkflowSides`. -/
structure Sides where
  targetChanged : Bool
  sourceChanged : Bool
  converged : Bool
  displaced : Bool
  stale : Bool
deriving DecidableEq, Repr

/-- Rust `WorkflowVerdict`. -/
inductive Verdict where
  | keep
  | carry
  | diverged
  | evidenceStale
deriving DecidableEq, Repr

/-- Rust `EvidenceSides`. -/
structure Evidence where
  holderStands : Bool
  otherStands : Bool
  otherChanged : Bool
  holderRewrites : Bool
  otherRewrites : Bool
  joined : Bool
  carried : Bool
  approved : Bool
deriving DecidableEq, Repr

/-- Rust `evidence_stale`. -/
def evidenceStale (e : Evidence) : Bool :=
  if e.holderStands then e.otherChanged
  else (e.carried && e.approved) || (e.joined && e.otherRewrites) ||
    (e.otherStands && (e.otherRewrites || (e.carried && !e.holderRewrites)))

/-- Rust `decide_workflow`. -/
def decideWorkflow (s : Sides) : Verdict :=
  if s.converged || (!s.sourceChanged && !s.targetChanged) then .keep
  else if (s.sourceChanged && s.targetChanged) || s.displaced then .diverged
  else if s.stale then .evidenceStale
  else if s.sourceChanged then .carry
  else .keep

/-- A fact as one commit holds it. -/
structure Fact where
  revision : Nat
  written : Nat
deriving DecidableEq

/-- One fact evidence read: the revision it read, and each side's. -/
structure Read where
  stamp : Nat
  target : Fact
  source : Fact
  bases : List Fact
  approved : Bool
  /-- Rust `ReadOf::Aspect(_, Some(_))`. -/
  presence : Bool

/-- What a fact is of what a merge writes, and of the revision it is at. -/
structure Views where
  view : Nat → Nat
  content : Nat → Nat

/-- Rust `EvidenceMerge::read_stale`: one read against every base. The target holds
the evidence, or the source does and the merge carries it. -/
def Read.stale (v : Views) (carried : Bool) (r : Read) : Bool :=
  let holder := if carried then r.source else r.target
  let other := if carried then r.target else r.source
  r.bases.any fun base =>
    evidenceStale
      ⟨holder.revision == r.stamp, other.revision == r.stamp,
        v.view other.written != v.view base.written, holder.written != base.written,
        other.written != base.written, r.presence, carried, r.approved⟩

/-- A fact is what the write of its revision made it. A presence is its own revision. -/
structure Sound (v : Views) (r : Read) : Prop where
  source : v.content r.source.revision = v.view r.source.written
  target : v.content r.target.revision = v.view r.target.written
  presence : r.presence = true → ∀ revision, v.content revision = revision
  whole : r.presence = false → ∀ a b, v.view a = v.view b → a = b

/-- What a merge makes of a fact. -/
inductive Merged (v : Views) (r : Read) : Fact → Prop where
  /-- The source changed nothing, or the sides were reconciled to the target's. -/
  | kept (why : (∀ base ∈ r.bases, r.source.written = base.written) ∨
      ∃ base ∈ r.bases, r.target.written ≠ base.written) : Merged v r r.target
  /-- Only the source changed it, so the merge writes the source's. -/
  | taken (still : ∀ base ∈ r.bases, r.target.written = base.written)
      (moved : r.source.written ≠ r.target.written) (after : Fact)
      (same : after.written = r.source.written)
      (holds : v.content after.revision = v.view after.written)
      (unread : r.presence = false → after.revision ≠ r.stamp) : Merged v r after
  /-- Both changed it, and a policy or a comparator put a value together. -/
  | joined (target : ∃ base ∈ r.bases, r.target.written ≠ base.written)
      (source : ∃ base ∈ r.bases, r.source.written ≠ base.written) (after : Fact)
      (unread : r.presence = false → after.revision ≠ r.stamp) : Merged v r after

theorem not_stale {v : Views} {carried : Bool} {r : Read} (sound : r.stale v carried = false)
    {base : Fact} (member : base ∈ r.bases) :
    evidenceStale
      ⟨(if carried then r.source else r.target).revision == r.stamp,
        (if carried then r.target else r.source).revision == r.stamp,
        v.view (if carried then r.target else r.source).written != v.view base.written,
        (if carried then r.source else r.target).written != base.written,
        (if carried then r.target else r.source).written != base.written,
        r.presence, carried, r.approved⟩ = false := by
  simp only [Read.stale, List.any_eq_false, Bool.not_eq_true] at sound
  exact sound base member

/-- Evidence the merge carries stands on the merged records only where it stood. -/
theorem carried_evidence_never_rises {v : Views} {r : Read} {after : Fact}
    (based : r.bases ≠ []) (facts : Sound v r) (sound : r.stale v true = false)
    (merged : Merged v r after) (stands : after.revision = r.stamp) :
    r.source.revision = r.stamp := by
  by_cases fell : r.source.revision = r.stamp
  · exact fell
  · exfalso
    obtain ⟨first, rest, shape⟩ := List.exists_cons_of_ne_nil based
    have member : first ∈ r.bases := by simp [shape]
    cases merged with
    | kept why =>
      rcases why with same | ⟨base, there, moved⟩
      · have := not_stale sound member
        simp [evidenceStale, fell, stands, same first member] at this
      · have := not_stale sound there
        simp [evidenceStale, fell, stands, moved] at this
    | taken _ _ _ same holds unread =>
      cases kind : r.presence
      · exact unread kind stands
      · have own := facts.presence kind
        rw [same, ← facts.source, own, own] at holds
        exact fell (holds.symm.trans stands)
    | joined target _ _ unread =>
      cases kind : r.presence
      · exact unread kind stands
      · obtain ⟨base, there, moved⟩ := target
        have := not_stale sound there
        simp [evidenceStale, fell, kind, moved] at this

/-- Evidence of a target's own instance stands after a merge only where it stood. -/
theorem kept_evidence_never_rises {v : Views} {r : Read} {after : Fact}
    (based : r.bases ≠ []) (sound : r.stale v false = false)
    (merged : Merged v r after) (stands : after.revision = r.stamp) :
    r.target.revision = r.stamp := by
  by_cases fell : r.target.revision = r.stamp
  · exact fell
  · exfalso
    obtain ⟨first, rest, shape⟩ := List.exists_cons_of_ne_nil based
    have member : first ∈ r.bases := by simp [shape]
    cases merged with
    | kept => exact fell stands
    | taken still moved _ _ _ unread =>
      cases kind : r.presence
      · exact unread kind stands
      · have := not_stale sound member
        rw [still first member] at moved
        simp [evidenceStale, fell, kind, moved] at this
    | joined _ source _ unread =>
      cases kind : r.presence
      · exact unread kind stands
      · obtain ⟨base, there, moved⟩ := source
        have := not_stale sound there
        simp [evidenceStale, fell, kind, moved] at this

/-- A carried approval read what the merged records hold. -/
theorem carried_approval_reads_what_is_merged {v : Views} {r : Read} {after : Fact}
    (based : r.bases ≠ []) (facts : Sound v r) (kind : r.presence = false)
    (approved : r.approved = true) (sound : r.stale v true = false)
    (merged : Merged v r after) : v.view after.written = v.content r.stamp := by
  obtain ⟨first, rest, shape⟩ := List.exists_cons_of_ne_nil based
  have member : first ∈ r.bases := by simp [shape]
  have holder : r.source.revision = r.stamp := by
    by_cases stood : r.source.revision = r.stamp
    · exact stood
    · have := not_stale sound member
      simp [evidenceStale, stood, approved] at this
  have still : ∀ base ∈ r.bases, r.target.written = base.written := by
    intro base there
    have := not_stale sound there
    simp [evidenceStale, holder] at this
    exact facts.whole kind _ _ this
  have read : v.view r.source.written = v.content r.stamp := by rw [← facts.source, holder]
  cases merged with
  | kept why =>
    rcases why with same | ⟨base, there, moved⟩
    · rw [still first member, ← same first member, read]
    · exact absurd (still base there) moved
  | taken _ _ _ same => rw [same, read]
  | joined target =>
    obtain ⟨base, there, moved⟩ := target
    exact absurd (still base there) moved

/-- An approval of the target's own that stood stands at the revision it read. -/
theorem kept_approval_stands {v : Views} {r : Read} {after : Fact}
    (based : r.bases ≠ []) (facts : Sound v r) (kind : r.presence = false)
    (sound : r.stale v false = false) (stood : r.target.revision = r.stamp)
    (merged : Merged v r after) : after.revision = r.stamp := by
  obtain ⟨first, rest, shape⟩ := List.exists_cons_of_ne_nil based
  have member : first ∈ r.bases := by simp [shape]
  have same : ∀ base ∈ r.bases, r.source.written = base.written := by
    intro base there
    have := not_stale sound there
    simp [evidenceStale, stood] at this
    exact facts.whole kind _ _ this
  cases merged with
  | kept => exact stood
  | taken still moved =>
    exact absurd ((same first member).trans (still first member).symm) moved
  | joined _ source =>
    obtain ⟨base, there, moved⟩ := source
    exact absurd (same base there) moved

/-- `WorkflowMergePreservesEvidenceSoundness`. -/
theorem workflow_merge_preserves_evidence_soundness {v : Views} {r : Read} {after : Fact}
    (based : r.bases ≠ []) (facts : Sound v r) (merged : Merged v r after) :
    (r.stale v true = false → after.revision = r.stamp → r.source.revision = r.stamp) ∧
      (r.stale v false = false → after.revision = r.stamp → r.target.revision = r.stamp) ∧
      (r.presence = false → r.approved = true → r.stale v true = false →
        v.view after.written = v.content r.stamp) ∧
      (r.presence = false → r.stale v false = false → r.target.revision = r.stamp →
        after.revision = r.stamp) :=
  ⟨fun sound => carried_evidence_never_rises based facts sound merged,
    fun sound => kept_evidence_never_rises based sound merged,
    fun kind approved sound =>
      carried_approval_reads_what_is_merged based facts kind approved sound merged,
    fun kind sound stood => kept_approval_stands based facts kind sound stood merged⟩

/-- A merge that writes again what its source holds changes nothing of it. -/
theorem unchanged_side_is_not_stale {v : Views} {r : Read} (carried : Bool)
    (stands : (if carried then r.source else r.target).revision = r.stamp)
    (unchanged : ∀ base ∈ r.bases,
      (if carried then r.target else r.source).written = base.written) :
    r.stale v carried = false := by
  simp only [Read.stale, List.any_eq_false, Bool.not_eq_true]
  intro base there
  simp [evidenceStale, stands, unchanged base there]

/-! ## Whole instances -/

theorem carry_iff (s : Sides) :
    decideWorkflow s = .carry ↔
      s.sourceChanged = true ∧ s.targetChanged = false ∧ s.converged = false ∧
        s.displaced = false ∧ s.stale = false := by
  rcases s with ⟨_ | _, _ | _, _ | _, _ | _, _ | _⟩ <;> decide

theorem divergent_histories_conflict (s : Sides) (source : s.sourceChanged = true)
    (target : s.targetChanged = true) (apart : s.converged = false) :
    decideWorkflow s = .diverged := by
  simp [decideWorkflow, source, target, apart]

theorem stale_evidence_conflicts (s : Sides) (stale : s.stale = true)
    (apart : s.converged = false)
    (moved : s.sourceChanged = true ∨ s.targetChanged = true) :
    decideWorkflow s = .diverged ∨ decideWorkflow s = .evidenceStale := by
  rcases s with ⟨_ | _, _ | _, _ | _, _ | _, _ | _⟩ <;> simp_all [decideWorkflow]

/-- What a clean verdict makes of an instance's history. -/
def mergedHistory {History : Type} (verdict : Verdict) (target source : History) :
    Option History :=
  match verdict with
  | .keep => some target
  | .carry => some source
  | .diverged | .evidenceStale => none

/-- A merged instance is one side's history, and the target's where it had a change of
its own the source has not. -/
theorem merge_takes_one_history {History : Type} {s : Sides} {target source merged : History}
    (clean : mergedHistory (decideWorkflow s) target source = some merged) :
    (merged = target ∨ merged = source) ∧ (s.targetChanged = true → merged = target) := by
  cases decided : decideWorkflow s <;> simp [decided, mergedHistory] at clean
  · exact ⟨.inl clean.symm, fun _ => clean.symm⟩
  · refine ⟨.inr clean.symm, fun changed => ?_⟩
    have := ((carry_iff s).mp decided).2.1
    simp [changed] at this

/-- A live instance and the place it has: its lineage and the record it is about. -/
structure Live where
  instance_ : Nat
  place : Nat × Nat
deriving DecidableEq, Repr

/-- No two live instances have one place. -/
def PlacesSingle (live : List Live) : Prop :=
  ∀ a ∈ live, ∀ b ∈ live, a.place = b.place → a = b

/-- Rust `displaced` of a carried instance: another one has its place, and the merge
does not carry its end. -/
def placeTaken (live ended : List Live) (carried : Live) : Bool :=
  live.any fun held => held.place == carried.place && held != carried && !ended.contains held

/-- What carrying an instance, and others' ends, makes of the target's live ones. -/
def carry (live ended : List Live) (carried : Live) : List Live :=
  carried :: live.filter fun held => !ended.contains held

theorem carry_keeps_places_single {live ended : List Live} {carried : Live} {s : Sides}
    (single : PlacesSingle live) (checked : s.displaced = placeTaken live ended carried)
    (clean : decideWorkflow s = .carry) : PlacesSingle (carry live ended carried) := by
  have free : placeTaken live ended carried = false := by
    rw [← checked]; exact ((carry_iff s).mp clean).2.2.2.1
  simp only [placeTaken, List.any_eq_false, Bool.and_eq_true, beq_iff_eq, bne_iff_ne,
    Bool.not_eq_true', not_and, Bool.not_eq_false] at free
  have only : ∀ held ∈ live, ended.contains held = false →
      held.place = carried.place → held = carried := by
    intro held there stays same
    by_cases one : held = carried
    · exact one
    · have := free held there ⟨same, one⟩
      rw [stays] at this; cases this
  intro a ha b hb same
  simp only [carry, List.mem_cons, List.mem_filter, Bool.not_eq_true'] at ha hb
  rcases ha with rfl | ⟨ha, stayA⟩ <;> rcases hb with rfl | ⟨hb, stayB⟩
  · rfl
  · exact (only b hb stayB same.symm).symm
  · exact only a ha stayA same
  · exact single a ha b hb same

/-- Rust `WorkflowRefusal`, of a carried instance. -/
inductive Refusal where
  | operationUnsettled
  | approvalUnperformed
deriving DecidableEq

/-- Rust `WorkflowMergeParticipant::refusal`. -/
def refusal (live runsOnTarget unsettled unperformed : Bool) : Option Refusal :=
  if !live || !runsOnTarget then none
  else if unsettled then some .operationUnsettled
  else if unperformed then some .approvalUnperformed
  else none

/-- An approval opens its operation only where it was given, so none is left waiting on
the target. -/
theorem carried_approval_is_performed {live runs unsettled unperformed : Bool}
    (carried : refusal live runs unsettled unperformed = none) (alive : live = true)
    (here : runs = true) : unperformed = false ∧ unsettled = false := by
  cases unsettled <;> cases unperformed <;> simp_all [refusal]

/-! ## What each rule is for -/

/-- Every written fact is what its revision says. -/
def whole : Views := ⟨id, id⟩

/-- A fact the source approved at revision 2, which the target wrote since: the merge
would hold what nobody approved. -/
def overtaken : Read := ⟨2, ⟨3, 3⟩, ⟨2, 2⟩, [⟨1, 1⟩], true, false⟩

theorem unchecked_evidence_is_unsound :
    overtaken.stale whole true = true ∧
      ∃ after, Merged whole overtaken after ∧ whole.view after.written ≠ 2 :=
  ⟨by decide, ⟨3, 3⟩, .kept (.inr ⟨⟨1, 1⟩, by decide, by decide⟩), by decide⟩

/-- Carried beside another live instance of its place, checked or not. -/
theorem unchecked_place_is_shared :
    placeTaken [⟨1, (0, 0)⟩] [] ⟨2, (0, 0)⟩ = true ∧
      ¬ PlacesSingle (carry [⟨1, (0, 0)⟩] [] ⟨2, (0, 0)⟩) ∧
      placeTaken [⟨1, (0, 0)⟩] [⟨1, (0, 0)⟩] ⟨2, (0, 0)⟩ = false := by
  refine ⟨by decide, fun single => ?_, by decide⟩
  have := single ⟨2, (0, 0)⟩ (by simp [carry]) ⟨1, (0, 0)⟩ (by simp [carry]) rfl
  simp at this

/-- Evidence that fell on the source: collected at 2, and the fact is now at 4. -/
def fallen : Read := ⟨2, ⟨1, 1⟩, ⟨4, 4⟩, [⟨1, 1⟩], false, false⟩

/-- The same, stamped with the revision the merge writes at. -/
def restamped : Read := ⟨9, ⟨1, 1⟩, ⟨4, 4⟩, [⟨1, 1⟩], false, false⟩

/-- The merge writes 4 at revision 9. -/
def written : Views := ⟨id, fun revision => if revision = 9 then 4 else revision⟩

/-- Stamping a carried fact at the merge's own revision would make it stand again. -/
theorem restamped_evidence_rises :
    fallen.stale written true = false ∧ fallen.source.revision ≠ fallen.stamp ∧
      ∃ after, Merged written fallen after ∧ after.revision ≠ fallen.stamp ∧
        after.revision = restamped.stamp :=
  ⟨by decide, by decide, ⟨9, 4⟩,
    .taken (by decide) (by decide) _ rfl (by decide) (by decide), by decide, rfl⟩

/-- Something is there, or nothing is. -/
def present : Views := ⟨fun written => if written = 0 then 0 else 1, id⟩

/-- The target found the aspect there and cleared it. The source wrote it. -/
def cleared : Read := ⟨1, ⟨0, 0⟩, ⟨1, 7⟩, [⟨1, 5⟩], false, true⟩

theorem unchecked_presence_rises :
    cleared.stale present false = true ∧ cleared.target.revision ≠ cleared.stamp ∧
      Merged present cleared ⟨1, 7⟩ := by
  refine ⟨by decide, by decide, .joined ⟨⟨1, 5⟩, by decide, by decide⟩
    ⟨⟨1, 5⟩, by decide, by decide⟩ _ ?_⟩
  intro written; cases written

/-- The first merge wrote value 5 on the target at revision 8. The evidence read it at
2, on the source, after which nothing changed. -/
def writtenAgain : Read := ⟨2, ⟨8, 5⟩, ⟨2, 5⟩, [⟨2, 5⟩], false, false⟩

theorem revisions_compared_are_stale :
    writtenAgain.stale ⟨id, fun _ => 5⟩ true = false ∧
      (writtenAgain.target.revision ≠ (writtenAgain.bases.map Fact.revision).head!) := by
  decide

/-- Every verdict is reached. -/
theorem every_verdict_is_reached :
    decideWorkflow ⟨false, true, false, false, false⟩ = .carry ∧
      decideWorkflow ⟨true, false, false, false, false⟩ = .keep ∧
      decideWorkflow ⟨true, true, false, false, false⟩ = .diverged ∧
      decideWorkflow ⟨false, true, false, false, true⟩ = .evidenceStale := by decide

end SemanticGit.WorkflowMerge
