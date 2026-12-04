//! Select the bases, admit the asker, then resolve scopes and read verdicts
//! from the installed policy decision. Nothing here mints, reserves or writes.
//!
//! Order is a disclosure rule: the asker is admitted at the head before any
//! scope resolves, and a roster's disclosure is decided at the head before
//! the pinned scope resolves. A refused asker therefore gets the same answer
//! whether or not a scope exists, at the head or at a pin.

use worth_query_execution_attempt::facade::ports::AuthenticatedPrincipalInternalPort as _;
use worth_query_execution_contracts::facade::WorthQueryOperationAuthorizationRefusalKind as AuthorizationRefusal;

use worth_query_execution_runtime::facade::ports::ProductBranchInternalPort as _;

mod coordination;
