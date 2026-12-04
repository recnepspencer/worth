#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WorthQueryInboundTerminalIndexDenial {
    SourceRead(crate::facade::WorthQueryCommittedDispatchOutboxReadDenial),
    ReadRequest(worth_relational::facade::transactions::RelationalExecutionDenialCause),
    IndexUnavailable,
    ReconstructionWorkExhausted,
    WorldPairMismatch,
    NotExpired,
}
