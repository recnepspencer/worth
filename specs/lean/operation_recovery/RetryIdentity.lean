-- proof-mirror: workspaces/worth-query/crates/worth-query-execution/src/domain_computation/primary_graph/product_operation/operation_recovery/identity.rs:3-10 sha256:96d75b560c34a8698f3c4f13f17a1f9df6195946c4cf2ba1477f36c1b49f0989
-- The compiled Rust function compares identities using Eq. The model uses
-- lawful decidable equality on the identity supplied by the operation.
import Lean

namespace OperationRecovery

def accepts {Identity : Type} [DecidableEq Identity] (held current : Identity) : Bool :=
  decide (held = current)

theorem acceptsExactlyMatchingIdentities {Identity : Type} [DecidableEq Identity]
    (held current : Identity) : accepts held current = true ↔ held = current := by
  simp [accepts]

end OperationRecovery
