use worth_relational::facade::transactions::RelationalExecutionDenialCause as Cause;

pub enum SourceFactReadDenial {
    Unavailable,
    WorkLimitExceeded,
    Execution(Cause),
}
