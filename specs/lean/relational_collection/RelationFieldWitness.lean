-- proof-mirror: crates/worth-relational-publication/src/authority/commit/pipeline/artifact_execution/descriptive_touches/index.rs:62-75 sha256:d313c8847ea77a9fe6ef624c316693c0587ebb48995bc930155b99890ec46e7b
-- proof-mirror: workspaces/worth-query/crates/worth-query-execution-lineage/src/domain_computation/primary_graph/output_lineage/invalidation/fact_keys.rs:232-263 sha256:795af43ab000545c96a00aa5181009bc66877172c795ce7147628fa860a28b8f
-- proof-mirror: crates/worth-relational-publication/src/visibility/materialization/read_records/reader/pinned_read/relation_field_lookup.rs:134-161 sha256:b55f362bef010c1422ab2d3e77fca596968c6e624826fc0b798ef949aba88012
import Std

namespace RelationFieldWitness

/-- A Native posting emits both sides of a changed key. Absence has no posting. -/
def touches [DecidableEq κ] (before after : Option κ) (probe : κ) : Prop :=
  before ≠ after ∧ (before = some probe ∨ after = some probe)

/-- Every edge that enters or leaves the observed bucket marks its witness,
including when there were no prior matching edges. -/
theorem changedMembershipTouchesKey [DecidableEq κ]
    (before after : Option κ) (probe : κ)
    (moved : (before = some probe) ≠ (after = some probe)) :
    touches before after probe := by
  constructor
  · intro same
    exact moved (congrArg (fun key => key = some probe) same)
  · by_cases old : before = some probe
    · exact Or.inl old
    · by_cases new : after = some probe
      · exact Or.inr new
      · exact False.elim (moved (propext ⟨fun a => (old a).elim, fun a => (new a).elim⟩))

/-- Exact committed candidates are the Native bucket. Candidate projections
filter the live relation roster and compare the same field key in place. -/
theorem retainedBucketEqualsProjection
    (live : List α) (anchor hasKey : α → Bool) :
    (live.filter hasKey).filter anchor = (live.filter anchor).filter hasKey := by
  simp [List.filter_filter, Bool.and_comm]

end RelationFieldWitness
