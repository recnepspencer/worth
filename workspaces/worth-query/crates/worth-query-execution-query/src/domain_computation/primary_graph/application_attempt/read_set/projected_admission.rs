//! One admission and completion route for committed and applied projection data.
use super::*;
use worth_query_execution_attempt::facade::ports::AdmittedOperationExecutionPort as _;
use worth_query_execution_attempt::facade::ports::ApplicationReadAttemptAdmissionPort as _;

mod coordination;
