//! Branch quality gates, decided by the spine on every movement of a
//! governed branch's ref. A gate reads its one scope through the draft it
//! is given — a sealing commit's tracked draft, so the writer fence
//! re-proves every row it relied on, or a draft over the head a ref move
//! lands on, read under the writer lock. A refused gate names only itself:
//! its reasons may read rows the mover may not see.

use worth_authz::{Bypass, GateId};

use super::scoped::{load_scope, ScopeReading};
use crate::rows::Draft;
use crate::schema::{BranchPolicyDecl, GateDecl, GateLanding, InvariantScope, ScopedRow};
use crate::Error;

/// Whether `gate` holds over the rows `draft` holds for `landing`. A
/// refusal of its scope choice or of its check is a refusal of the gate.
pub(crate) fn gate_holds(
    gate: &GateDecl,
    landing: &GateLanding,
    draft: &mut Draft,
) -> Result<bool, Error> {
    let Some((scope, rows)) = gate_scope(gate, landing, draft)? else {
        return Ok(false);
    };
    Ok((gate.check)(landing, scope, &rows).is_ok())
}

/// The scope `gate` reads for `landing` and its rows in id order, every
/// read tracked; `None` when the gate refused to choose one.
pub(crate) fn gate_scope(
    gate: &GateDecl,
    landing: &GateLanding,
    draft: &mut Draft,
) -> Result<Option<(InvariantScope, Vec<ScopedRow>)>, Error> {
    let Ok(scope) = (gate.prepare)(landing) else {
        return Ok(None);
    };
    let reading = ScopeReading {
        table: gate.table,
        reads: &gate.reads,
        owner: gate.owner,
        follows: &[],
    };
    Ok(Some((scope, load_scope(&reading, draft, scope)?)))
}

/// Every gate of `policy` that refuses `landing` over `draft`, in
/// declaration order, with how each may be bypassed.
pub(crate) fn refused_gates(
    policy: &BranchPolicyDecl,
    landing: &GateLanding,
    draft: &mut Draft,
) -> Result<Vec<(GateId, Bypass)>, Error> {
    let mut refused = Vec::new();
    for gate in &policy.gates {
        if !gate_holds(gate, landing, draft)? {
            refused.push((gate.id, gate.bypass));
        }
    }
    Ok(refused)
}

/// Refuses at the first refused gate: for a ref move that makes no commit,
/// which has nowhere to record a bypass, so none is admitted.
pub(crate) fn require_gates(
    policy: &BranchPolicyDecl,
    landing: &GateLanding,
    draft: &mut Draft,
) -> Result<(), Error> {
    match refused_gates(policy, landing, draft)?.first() {
        None => Ok(()),
        Some(&(gate, _)) => Err(Error::GateRefused { gate }),
    }
}
