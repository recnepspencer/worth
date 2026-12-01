//! Native refusal values retained by the Query audience.
pub use crate::domain_computation::primary_graph::relational_execution_kind;
pub use worth_foundational::facade::{ContractValidationDenial, PortableAspectReadmissionDenial};
/// Original Native checkpoint recovery classes, retained by installation denials.
pub use worth_relational::facade::durability::{
    DurabilityError, RecoveryFailureClass, RelationalRecoveryStop,
};
/// Why the durable medium did not take a commit, carried by a refused commit's cause chain.
pub use worth_relational::facade::durability::{
    RelationalDurableMediumFailure, RelationalDurableMediumStop,
};
pub use worth_relational::facade::errors::{ErrorContext, ErrorOperation, RelationalSubsystem};
pub use worth_relational::facade::mvcc::{
    RelationalPredecessorBasisDenial, RelationalPredecessorBasisOrigin,
};
pub use worth_relational::facade::runtime::{
    CustomInvariantAccessDenial, CustomInvariantAccessDenialKind, CustomInvariantFailureCause,
};
pub use worth_relational::facade::transactions::{
    CommitExecutionDenial, CommitExecutionDenialKind, CommitPreparationReason,
    CustomInvariantFailurePhase, ExistingRecordTarget, RecordRef,
    RelationalCommitSemanticResultRefusal, ResultCustomInvariantFailureKind,
};
pub use worth_relational::facade::transactions::{
    ConflictClass, RecordAspectPatchDenial, RecordAspectPatchTarget, TransactionCommitError,
};

pub use worth_relational::facade::transactions::InvariantViolationFields;
