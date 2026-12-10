//! Stable refusal codes: one machine name per kind of front-door refusal,
//! so a panel or test can group refusals without parsing their message.

use worth_query_host::Error as HostError;

/// The stable code of `error`'s kind.
pub fn refusal_code(error: &HostError) -> &'static str {
    match error {
        HostError::Declaration(_) => "worth.declaration",
        HostError::Relational(_) => "worth.relational",
        HostError::Store(_) => "worth.store",
        HostError::Authz(_) => "worth.authorization",
        HostError::Exec(_) => "worth.execution_stopped",
        HostError::Unsupported { .. } => "worth.unsupported",
        HostError::Undeclared { .. } => "worth.undeclared",
        HostError::NotFound(_) => "worth.not_found",
        HostError::HomeClosed => "worth.home_closed",
        HostError::HoldersRemain(_) => "worth.holders_remain",
        HostError::Cursor(_) => "worth.cursor",
        HostError::Invariant { .. } => "worth.invariant",
        HostError::Contended { .. } => "worth.contended",
        HostError::UnknownCommit(_) => "worth.unknown_commit",
        HostError::UnknownBookmark => "worth.unknown_bookmark",
        HostError::BranchName { .. } => "worth.branch_name",
        HostError::StepUpRequired(_) => "worth.step_up_required",
        HostError::Withheld { .. } => "worth.withheld",
        HostError::GestureOpen(_) => "worth.gesture_open",
        HostError::SpeculativeEffect { .. } => "worth.speculative_effect",
        HostError::UndeclaredWrite { .. } => "worth.undeclared_write",
        HostError::Poisoned => "worth.poisoned",
    }
}
