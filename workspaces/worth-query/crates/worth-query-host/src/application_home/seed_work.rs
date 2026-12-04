//! Opening work follows the declared seed population. The ordinary Home
//! policy is resolved and installed independently of this opening request.

use worth_foundational::facade::{ExecutionBudget, ExecutionRequestPolicy};

// Includes the per-row allowance for graph admission, index creation and
// the byte work of serializing canonical records with small scalar fields.
const INITIAL_STATE_WORK_PER_ROW: u64 = 1 << 16;

pub(super) fn opening_policy(
    policy: ExecutionRequestPolicy,
    initial_state_rows: u64,
) -> ExecutionRequestPolicy {
    let Some(base) = policy.work_ceiling() else {
        return policy;
    };
    let seed_work = initial_state_rows.saturating_mul(INITIAL_STATE_WORK_PER_ROW);
    ExecutionRequestPolicy::new(
        policy.posture(),
        policy.determinism(),
        ExecutionBudget::new(
            policy.max_workers(),
            policy.charged_memory_bytes(),
            Some(base.saturating_add(seed_work)),
        ),
    )
}
