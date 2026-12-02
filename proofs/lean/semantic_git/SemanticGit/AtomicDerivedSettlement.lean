/-!
A single admitted settlement, relative to the target's previous head.
World commits both row groups together. Query cutover can be interrupted after
World performs and resumes from that same publication. Subscriber delivery
follows retirement of the coordinating branch guard.

proof-mirror: workspaces/worth-query/crates/worth-query-execution-attempt/src/domain_computation/primary_graph/provider/application_attempt_state/commit_preparation/relational_commit/commit_execution/settlement_publication/completion.rs:20-34 sha256:22d7b84b5f5e641bb8cd1825744bd1a544b0029c4d2ef2ba7a387963768aee9a
proof-mirror: workspaces/worth-query/crates/worth-query-execution-attempt/src/domain_computation/primary_graph/provider/application_attempt_state/commit_preparation/relational_commit/commit_execution/settlement_publication/completion.rs:69-94 sha256:397bc6a2bfe5203c38e42a851df4af6b3d2c08805093d53ff8bcafe95e119e52
proof-mirror: workspaces/worth-query/crates/worth-query-execution-attempt/src/domain_computation/primary_graph/provider/pending_application_publication/settlement.rs:130-175 sha256:e23a27def6788380ce102995421737cf8993773371256cb588bd7e4fc99b38bc
proof-mirror: workspaces/worth-query/crates/worth-query-execution-attempt/src/ports/predicate_retirement.rs:19-37 sha256:818b7153003f9bc852868445707a7c200941e0e4b67f2a6aadb1328c357e478a
proof-mirror: workspaces/worth-query/crates/worth-query-execution/src/domain_computation/primary_graph/product_operation/branch_merge/settlement_coupled.rs:151-183 sha256:6877d24e4382f244df778552645fae5edfaccbbd18c742a20eb19304dfe37ae9
proof-mirror: workspaces/worth-query/crates/worth-query-execution/src/domain_computation/primary_graph/product_operation/branch_merge/settlement_coupled.rs:192-207 sha256:a5ca249d0fce2b3843e408b4118fed504c82bc14c54d0e8ce8e90d10dada9508
proof-mirror: workspaces/worth-query/crates/worth-query-execution/src/domain_computation/primary_graph/product_operation/branch_merge/settlement_coupled.rs:233-260 sha256:ecafb5f94f26bea237803028aa7de03bbaf84387a95bbb7bc7cd7faff3a350fc
proof-mirror: workspaces/worth-query/crates/worth-query-execution/src/domain_computation/primary_graph/product_operation/branch_merge/settlement_coupled/execute.rs:139-162 sha256:070d6e7874b5968fc3d8553b450e1893475ca72368499bc75329b216c222ef93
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

end SemanticGit.AtomicDerivedSettlement
