/-
proof-mirror: workspaces/worth-query/crates/worth-query-execution-query/src/domain_computation/primary_graph/application_query/managed_index/admitted_read/decision.rs:211-261 sha256:4c4563058a12c13262ff2b8d138957655d68dd56f4a20a59efc33cf30cae10c8
proof-mirror: workspaces/worth-query/crates/worth-query-execution/src/domain_computation/primary_graph/product_operation/branch_merge/settlement_coupled/execute.rs:77-87 sha256:e941768316ef5e61ab0961ed09de4bebd378c8e6f640c5a2e4e168b7f36592af
proof-mirror: workspaces/worth-query/crates/worth-query-execution/src/domain_computation/primary_graph/product_operation/branch_merge/settlement_coupled/plan.rs:104-214 sha256:3fb235df1c002b513ddb531c71462c821d3d9f41fd993c53cb49d29a23947cbb
-/

/-
proof-mirror: workspaces/worth-query/crates/worth-query-execution-query/src/domain_computation/primary_graph/application_contribution/producer/synchronous_outputs/wave.rs:296-363 sha256:b42d7b7b95b4bcfd8111519d632231ee6b8b515df721344d2c9ef27a8f640be0
-/

import SemanticGit.CausalMergeSoundness

/-!
A single admitted settlement, relative to the target's previous head.
World commits both row groups together. Query cutover can be interrupted after
World performs and resumes from that same publication. Subscriber delivery
follows retirement of the coordinating branch guard.

proof-mirror: workspaces/worth-query/crates/worth-query-execution-attempt/src/domain_computation/primary_graph/provider/application_attempt_state/commit_preparation/relational_commit/commit_execution/settlement_publication/completion.rs:20-34 sha256:22d7b84b5f5e641bb8cd1825744bd1a544b0029c4d2ef2ba7a387963768aee9a
proof-mirror: workspaces/worth-query/crates/worth-query-execution-attempt/src/domain_computation/primary_graph/provider/application_attempt_state/commit_preparation/relational_commit/commit_execution/settlement_publication/completion.rs:69-94 sha256:397bc6a2bfe5203c38e42a851df4af6b3d2c08805093d53ff8bcafe95e119e52
proof-mirror: workspaces/worth-query/crates/worth-query-execution-lineage/src/domain_computation/primary_graph/output_lineage/invalidation/publication.rs:32-85 sha256:295680adbfee0a2bede5adcd48ebac9d54d069253f6fd653190d95e00650788b
proof-mirror: workspaces/worth-query/crates/worth-query-execution-attempt/src/domain_computation/primary_graph/provider/pending_application_publication/settlement.rs:93-171 sha256:7bb5284f072ad4730c845d9858af89f39c2cd8a26512fb8c7d396b7473b4e4de
proof-mirror: workspaces/worth-query/crates/worth-query-execution-attempt/src/ports/predicate_retirement.rs:19-37 sha256:818b7153003f9bc852868445707a7c200941e0e4b67f2a6aadb1328c357e478a
proof-mirror: workspaces/worth-query/crates/worth-query-execution/src/domain_computation/primary_graph/product_operation/branch_merge/settlement_coupled.rs:151-191 sha256:636cbf8dec3c3fe1b84b2bbbe0950054c3673fecd4b0c5a7e3a4edbc56067c76
proof-mirror: workspaces/worth-query/crates/worth-query-execution/src/domain_computation/primary_graph/product_operation/branch_merge/settlement_coupled.rs:192-213 sha256:bd6727c9ba9b3c6b58c7c4a60fefff3f369356594423fa700be67790b1f829a9
proof-mirror: workspaces/worth-query/crates/worth-query-execution/src/domain_computation/primary_graph/product_operation/branch_merge/settlement_coupled.rs:233-270 sha256:d6292c80a1d22af8831379d61f2427327b694a6521deb62516cc832f9741f4df
proof-mirror: workspaces/worth-query/crates/worth-query-execution/src/domain_computation/primary_graph/product_operation/branch_merge/settlement_coupled/execute.rs:148-184 sha256:8be3a8c4eba57d34fdd24a6702ff160ffd081b7145b801d44ff8da0dcdff63ce
proof-mirror: workspaces/worth-query/crates/worth-query-execution-lineage/src/domain_computation/primary_graph/provider/branch_commit_coordination.rs:26-31 sha256:3b6d0c0111a7552d9870ba41a9cb497f3dc0e016956ca0bf117af88e0ab3da32
proof-mirror: workspaces/worth-query/crates/worth-query-execution-lineage/src/domain_computation/primary_graph/provider/branch_commit_coordination.rs:128-139 sha256:3b53faa04f73500259649b700daecf726446eab93f8e0054aa2732042a0ff9cf
-/
namespace SemanticGit.AtomicDerivedSettlement

structure Commit where
  parent : Nat
  authored : List Nat
  derived : List Nat
  deriving DecidableEq

inductive Cutover where
  | pending
  | installed
  | released
  | notified
  deriving DecidableEq

structure Publication where
  commit : Commit
  cutover : Cutover

/-- No publication is issued when candidate preparation refuses. -/
def attempt (parent : Nat) (authored : List Nat) (outputs : Option (List Nat)) :
    Option Publication :=
  outputs.map fun derived => ⟨⟨parent, authored, derived⟩, .pending⟩

def head (parent : Nat) (publication : Option Publication) : Nat :=
  match publication with
  | none => parent
  | some p => p.commit.parent + 1

/-- Replay consumes pending cutover, preserving the original World occurrence. -/
def resume (p : Publication) : Publication :=
  match p.cutover with
  | .pending => { p with cutover := .installed }
  | _ => p

def release (p : Publication) : Publication :=
  match p.cutover with
  | .installed => { p with cutover := .released }
  | _ => p

def wake (p : Publication) : Publication :=
  match p.cutover with
  | .released => { p with cutover := .notified }
  | _ => p

theorem SettlementCoupledAtomicity (parent : Nat) (authored derived : List Nat) :
    ∃ p, attempt parent authored (some derived) = some p ∧
      head parent (some p) = parent + 1 ∧ p.commit = ⟨parent, authored, derived⟩ :=
  ⟨_, rfl, rfl, rfl⟩

theorem refusal_preserves_head_and_retry (parent : Nat) (authored derived : List Nat) :
    head parent (attempt parent authored none) = parent ∧
      head (head parent (attempt parent authored none))
        (attempt (head parent (attempt parent authored none)) authored (some derived)) =
          parent + 1 :=
  ⟨rfl, rfl⟩

theorem replay_settles_once (p : Publication) :
    (resume p).commit = p.commit ∧ resume (resume p) = resume p := by
  cases p with
  | mk commit cutover => cases cutover <;> exact ⟨rfl, rfl⟩

theorem wakes_require_release (p : Publication) (fresh : p.cutover ≠ .notified) :
    (wake p).cutover = .notified ↔ p.cutover = .released := by
  cases p with
  | mk commit cutover => cases cutover <;> simp_all [wake]

/-- The authenticated move selects whether target-parent read custody exists.
An authored probe uses the candidate rows in every settlement. -/
def spatialProbe (basis : CausalMergeSoundness.ManagedReadBasis)
    (causalMerge : Bool) (parent candidate : List Nat) (accepts : Nat → Bool) :
    Option (List Nat) :=
  match basis with
  | .authored => some (candidate.filter accepts)
  | .settledParent => if causalMerge then some (parent.filter accepts) else none
  | .priorOutput => none

theorem AuthoredProbeFindsPreviouslyAbsentHit (parent candidate : List Nat)
    (accepts : Nat → Bool) (hit : Nat) (absent : hit ∉ parent) (present : hit ∈ candidate)
    (accepted : accepts hit = true) :
    ∃ hits, spatialProbe .authored true parent candidate accepts = some hits ∧
      hit ∈ hits ∧ hit ∉ parent.filter accepts := by
  exact ⟨_, rfl, List.mem_filter.mpr ⟨present, accepted⟩,
    fun previous => absent (List.mem_filter.mp previous).1⟩

theorem DirectedPatchCannotReadSettledParent (parent candidate : List Nat)
    (accepts : Nat → Bool) :
    spatialProbe .settledParent false parent candidate accepts = none := rfl

/-- Assemble the selected lineage in dependency order, then move the target
    once. If a selected producer refuses, the branch still holds its parent. -/
def settleSelected (parent : Nat) (authored : List Nat) (moved : List Bool)
    (dependencies : List (List Nat)) (prepare : List Bool → Option (List Nat)) :
    Option Publication :=
  (CausalMergeSoundness.selectedInOrder moved dependencies).bind fun selected =>
    attempt parent authored (prepare selected)

theorem transitive_settlement_moves_once
    (parent : Nat) (authored derived : List Nat) (moved selected : List Bool)
    (dependencies : List (List Nat)) (prepare : List Bool → Option (List Nat))
    (ordered : CausalMergeSoundness.selectedInOrder moved dependencies = some selected)
    (allPrepared : prepare selected = some derived) :
    ∃ published, settleSelected parent authored moved dependencies prepare = some published ∧
      (resume published).commit = ⟨parent, authored, derived⟩ ∧
      head parent (some (resume published)) = parent + 1 := by
  simp [settleSelected, ordered, allPrepared, attempt, resume, head]

theorem transitive_refusal_preserves_parent
    (parent : Nat) (authored : List Nat) (moved selected : List Bool)
    (dependencies : List (List Nat)) (prepare : List Bool → Option (List Nat))
    (ordered : CausalMergeSoundness.selectedInOrder moved dependencies = some selected)
    (refused : prepare selected = none) :
    head parent (settleSelected parent authored moved dependencies prepare) = parent := by
  simp [settleSelected, ordered, refused, attempt, head]

end SemanticGit.AtomicDerivedSettlement
