/// Explicit repair result; ordinary exact lookup never invokes this lane.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WorthQueryInboundIndexRepairDenial {
    SourceRead(crate::facade::WorthQueryCommittedDispatchOutboxReadDenial),
    ExecutionDenied(
        Result<
            crate::facade::WorthQueryProviderSessionDenialKind,
            crate::facade::WorthQueryProviderSessionControlStopKind,
        >,
    ),
    ForeignPhase,
    ForeignVerifier,
    IndexUnavailable,
    ReconstructionWorkExhausted,
    WorldPairMismatch,
}
