#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WorthQueryInboundCompletionReadDenial {
    SourceRead(crate::facade::WorthQueryCommittedDispatchOutboxReadDenial),
    ReadRequest(worth_relational::facade::transactions::RelationalExecutionDenialCause),
    AmbiguousCorrelation,
    Malformed,
    CommitUnavailable,
    ReconstructionWorkExhausted,
}
