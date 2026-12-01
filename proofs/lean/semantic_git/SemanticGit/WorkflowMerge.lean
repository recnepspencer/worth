/-!
# Evidence is as sound after a merge as where it was collected
(`WorkflowMergePreservesEvidenceSoundness`)



proof-mirror: crates/worth-merge-algebra/src/workflow.rs:10-22 sha256:882f9460e59b7d0b22464bdd16ac669dde9463f0f8df99fc2fcbc63bdb7f08e2
proof-mirror: crates/worth-merge-algebra/src/workflow.rs:25-32 sha256:bb6b015c6d9e222f0ef1b969e405adc141fc34e5521b78ebb64d44dac2ce83be
proof-mirror: crates/worth-merge-algebra/src/workflow.rs:36-48 sha256:1f8580c561be7a47ade60a9a7efe224da1592c04ec903874c3f83a89cf423871
proof-mirror: crates/worth-merge-algebra/src/workflow.rs:63-69 sha256:80a01293c2843bb1da582944bd4d45fa3f73c77b7b265317d85d1ec7de7855c9
proof-mirror: workspaces/worth-query/crates/worth-query-execution-attempt/src/domain_computation/primary_graph/workflow/merge/evidence.rs:142-166 sha256:7e8683fdfc8ae6d7cb944172d53a317e1378bce664219d2c134ec8ae7b9132ed
proof-mirror: workspaces/worth-query/crates/worth-query-execution-attempt/src/domain_computation/primary_graph/workflow/merge/evidence.rs:92-118 sha256:d2384291847fa18cc36714ec2dc7deb915a08053e6bcc5b8517fd2bcb05c26fb
proof-mirror: workspaces/worth-query/crates/worth-query-execution-attempt/src/domain_computation/primary_graph/workflow/merge/participant.rs:118-163 sha256:a39d993d8e5e8e8cdca134d5207d085e7a5c1a22b5ac5e729b67d14c32ae0ed7
proof-mirror: workspaces/worth-query/crates/worth-query-execution-attempt/src/domain_computation/primary_graph/workflow/merge/participant.rs:200-234 sha256:f951dfeedd589a2c8aa7c65b512128cdb1a658eecb39c95e787f3876e27adf55
proof-mirror: workspaces/worth-query/crates/worth-query-execution-attempt/src/domain_computation/primary_graph/workflow/merge/participant.rs:237-253 sha256:18f8695256f25e4d691dccf30c31ffc0c145970dace9ede3cd66c8a71e26d8d4
proof-mirror: workspaces/worth-query/crates/worth-query-execution-attempt/src/domain_computation/primary_graph/workflow/merge/participant.rs:255-277 sha256:503a72c5f9ab255455dcda62ca96da0eb330f8ded5d5d86f9628c4e15c1b58fe
proof-mirror: crates/worth-merge-algebra/src/workflow.rs:86-98 sha256:242aa8bb60f08e831d2d907c6e95a241d141cb573972edaf901a7e0a14be7be1

Models the workflow verdict kernel (`crates/worth-merge-algebra/src/workflow.rs`) and
how the workflow participant calls it, over facts evidence read and instances a merge
carries whole. A fact is a revision, and a revision names one write, so what it holds
is a function of it (`content`). A merge leaves a fact at the target's revision or
writes it anew, at a revision no evidence was collected at. Presence facts carry what
they hold as their revision, so `kept_evidence_never_rises` and
`carried_evidence_never_rises` are of written facts alone.

* `workflow_merge_preserves_evidence_soundness`: an approval a merge brings to the
  target read exactly what the merged records hold, and an approval standing on the
  side whose instance changed stands after it.
* `carried_evidence_never_rises`, `kept_evidence_never_rises`: evidence that fell does
  not stand on the merged records.
* `merge_takes_one_history`: a merged instance is one side's, never put together.
* `carry_keeps_places_single`: a carried instance takes no place another holds.
* `divergent_histories_conflict`, `stale_evidence_conflicts`: each conflict is found.
* `unchecked_evidence_is_unsound`, `unchecked_place_is_shared`, `restamped_evidence_rises`:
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
  stamp : Nat
  holder : Nat
  other : Nat
  base : Nat
  carried : Bool
  approved : Bool
deriving DecidableEq, Repr

/-- Rust `evidence_stale`. -/
def evidenceStale (e : Evidence) : Bool :=
  if e.holder = e.stamp then e.other != e.base
  else e.carried && (e.approved || e.other == e.stamp)

/-- Rust `decide_workflow`. -/
def decideWorkflow (s : Sides) : Verdict :=
  if s.converged || (!s.sourceChanged && !s.targetChanged) then .keep
  else if (s.sourceChanged && s.targetChanged) || s.displaced then .diverged
  else if s.stale then .evidenceStale
  else if s.sourceChanged then .carry
  else .keep

/-- One fact evidence read: the revision it read, and each side's. -/
structure Read where
  stamp : Nat
  target : Nat
  source : Nat
  bases : List Nat
  approved : Bool

/-- Rust `EvidenceMerge::stale_read`: one read against every base. The target holds
the evidence, or the source does and the merge carries it. -/
def Read.stale (carried : Bool) (r : Read) : Bool :=
  r.bases.any fun base =>
    evidenceStale
      ⟨r.stamp, if carried then r.source else r.target,
        if carried then r.target else r.source, base, carried, r.approved⟩

/-- What a merge makes of a fact: the revision it has after it, and what it holds. -/
inductive Merged (content : Nat → Nat) (fresh : Nat) (r : Read) : Nat → Nat → Prop where
  /-- The source changed nothing, or the sides were reconciled to the target's. -/
  | kept (why : (∀ base ∈ r.bases, r.source = base) ∨ ∃ base ∈ r.bases, r.target ≠ base) :
      Merged content fresh r r.target (content r.target)
  /-- Only the source changed it, so the merge writes the source's. -/
  | taken (still : ∀ base ∈ r.bases, r.target = base) (moved : r.source ≠ r.target) :
      Merged content fresh r fresh (content r.source)
  /-- Both changed it, and a policy or a comparator put a value together. -/
  | joined (target : ∃ base ∈ r.bases, r.target ≠ base) (source : ∃ base ∈ r.bases, r.source ≠ base)
      (value : Nat) : Merged content fresh r fresh value

theorem carried_stands {r : Read} (sound : r.stale true = false)
    (approved : r.approved = true) (based : r.bases ≠ []) :
    r.source = r.stamp ∧ ∀ base ∈ r.bases, r.target = base := by
  simp only [Read.stale, List.any_eq_false] at sound
  obtain ⟨first, rest, shape⟩ := List.exists_cons_of_ne_nil based
  have holder : r.source = r.stamp := by
    have := sound first (by simp [shape])
    by_cases h : r.source = r.stamp
    · exact h
    · simp [evidenceStale, h, approved] at this
  refine ⟨holder, fun base member => ?_⟩
  have := sound base member
  simpa [evidenceStale, holder] using this

theorem held_stands {r : Read} (sound : r.stale false = false) (stands : r.target = r.stamp) :
    ∀ base ∈ r.bases, r.source = base := by
  simp only [Read.stale, List.any_eq_false] at sound
  intro base member
  have := sound base member
  simpa [evidenceStale, stands] using this

/-- `WorkflowMergePreservesEvidenceSoundness`. A carried approval read what the merged
records hold. One standing where the other side's merge finds it stands at the very
revision it was collected at. -/
theorem workflow_merge_preserves_evidence_soundness {content : Nat → Nat} {fresh : Nat}
    {r : Read} {revision value : Nat} (based : r.bases ≠ [])
    (merged : Merged content fresh r revision value) :
    (r.stale true = false → r.approved = true → value = content r.stamp) ∧
      (r.stale false = false → r.target = r.stamp →
        revision = r.stamp ∧ value = content r.stamp) := by
  obtain ⟨first, rest, shape⟩ := List.exists_cons_of_ne_nil based
  have member : first ∈ r.bases := by simp [shape]
  constructor
  · intro sound approved
    obtain ⟨holder, still⟩ := carried_stands sound approved based
    cases merged with
    | kept why =>
      rcases why with same | ⟨base, there, moved⟩
      · rw [still first member, ← same first member, holder]
      · exact absurd (still base there) moved
    | taken => rw [holder]
    | joined target =>
      obtain ⟨base, there, moved⟩ := target
      exact absurd (still base there) moved
  · intro sound stands
    have same := held_stands sound stands
    cases merged with
    | kept => exact ⟨stands, by rw [stands]⟩
    | taken still moved =>
      exact absurd ((same first member).trans (still first member).symm) moved
    | joined _ source =>
      obtain ⟨base, there, moved⟩ := source
      exact absurd (same base there) moved

/-- Evidence of a target's own instance stands after a merge only where it stood. -/
theorem kept_evidence_never_rises {content : Nat → Nat} {fresh : Nat} {r : Read}
    {revision value : Nat} (unread : r.stamp ≠ fresh)
    (merged : Merged content fresh r revision value) (stands : revision = r.stamp) :
    r.target = r.stamp := by
  cases merged with
  | kept => exact stands
  | taken => exact absurd stands.symm unread
  | joined => exact absurd stands.symm unread

/-- Carried evidence stands on the merged records only where it stood on its own. -/
theorem carried_evidence_never_rises {content : Nat → Nat} {fresh : Nat} {r : Read}
    {revision value : Nat} (based : r.bases ≠ []) (unread : r.stamp ≠ fresh)
    (sound : r.stale true = false) (merged : Merged content fresh r revision value)
    (stands : revision = r.stamp) : r.source = r.stamp := by
  have target := kept_evidence_never_rises unread merged stands
  obtain ⟨first, rest, shape⟩ := List.exists_cons_of_ne_nil based
  simp only [Read.stale, List.any_eq_false] at sound
  have := sound first (by simp [shape])
  by_cases h : r.source = r.stamp
  · exact h
  · simp [evidenceStale, h, target] at this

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

/-- Rust `displaced` of a carried instance: another one has its place. -/
def placeTaken (live : List Live) (carried : Live) : Bool :=
  live.any fun held => held.place == carried.place && held != carried

/-- What carrying an instance makes of the target's live ones. -/
def carry (live : List Live) (carried : Live) : List Live := carried :: live

theorem carry_keeps_places_single {live : List Live} {carried : Live} {s : Sides}
    (single : PlacesSingle live) (checked : s.displaced = placeTaken live carried)
    (clean : decideWorkflow s = .carry) : PlacesSingle (carry live carried) := by
  have free : placeTaken live carried = false := by
    rw [← checked]; exact ((carry_iff s).mp clean).2.2.2.1
  simp only [placeTaken, List.any_eq_false, Bool.and_eq_true, beq_iff_eq, bne_iff_ne,
    not_and, Decidable.not_not] at free
  intro a ha b hb same
  simp only [carry, List.mem_cons] at ha hb
  rcases ha with rfl | ha <;> rcases hb with rfl | hb
  · rfl
  · exact (free b hb same.symm).symm
  · exact free a ha same
  · exact single a ha b hb same

/-! ## What each rule is for -/

/-- A fact the source approved at revision 2, which the target wrote since: the merge
would hold what nobody approved. -/
def overtaken : Read := ⟨2, 3, 2, [1], true⟩

theorem unchecked_evidence_is_unsound :
    overtaken.stale true = true ∧
      ∃ revision value, Merged id 9 overtaken revision value ∧ value ≠ id overtaken.stamp :=
  ⟨by decide, 3, 3, .kept (.inr ⟨1, by decide, by decide⟩), by decide⟩

/-- Carried beside another live instance of its place, checked or not. -/
theorem unchecked_place_is_shared :
    placeTaken [⟨1, (0, 0)⟩] ⟨2, (0, 0)⟩ = true ∧
      ¬ PlacesSingle (carry [⟨1, (0, 0)⟩] ⟨2, (0, 0)⟩) := by
  refine ⟨by decide, fun single => ?_⟩
  have := single ⟨2, (0, 0)⟩ (by simp [carry]) ⟨1, (0, 0)⟩ (by simp [carry]) rfl
  simp at this

/-- Evidence that fell on the source: collected at 2, and the fact is now at 4. -/
def fallen : Read := ⟨2, 1, 4, [1], false⟩

/-- Stamping a carried fact at the merge's own revision would make it stand again. -/
def restamped (fresh : Nat) (r : Read) : Read := { r with stamp := fresh }

theorem restamped_evidence_rises :
    fallen.stale true = false ∧ fallen.source ≠ fallen.stamp ∧
      ∃ revision value, Merged id 9 fallen revision value ∧
        revision = (restamped 9 fallen).stamp ∧ revision ≠ fallen.stamp :=
  ⟨by decide, by decide, 9, 4, .taken (by decide) (by decide), rfl, by decide⟩

/-- Every verdict is reached. -/
theorem every_verdict_is_reached :
    decideWorkflow ⟨false, true, false, false, false⟩ = .carry ∧
      decideWorkflow ⟨true, false, false, false, false⟩ = .keep ∧
      decideWorkflow ⟨true, true, false, false, false⟩ = .diverged ∧
      decideWorkflow ⟨false, true, false, false, true⟩ = .evidenceStale := by decide

end SemanticGit.WorkflowMerge
