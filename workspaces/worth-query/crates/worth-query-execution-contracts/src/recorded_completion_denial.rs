#[derive(Debug)]
pub enum WorthQueryRecordedCompletionDenial {
    World(worth_runtime_world::facade::RuntimeWorldRecoveryDenial),
    Pending,
    Refused(worth_runtime_world::facade::WorldRecoveredContinuationDenial),
    EvidenceRequired,
    Indeterminate,
    Source(crate::facade::WorthQueryInboundCompletionReadDenial),
    Terminal(crate::facade::WorthQueryInboundTerminalIndexDenial),
    PublicationMismatch,
}
