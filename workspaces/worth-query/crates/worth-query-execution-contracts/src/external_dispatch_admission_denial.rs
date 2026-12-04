#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WorthQueryExternalDispatchAdmissionDenial {
    ForeignRelationalRuntime,
    ForeignProductWorld,
    PublicationCommitMismatch,
    MissingInboundOperationSlot,
    AlreadyCompleted,
    CompletedTransportRetained,
    TerminalIndexUnavailable,
    AttemptIdentityExhausted,
    DurableAttemptRecordRequired,
}

impl From<crate::terminal_effect_refusal::WorthQueryTerminalEffectRefusal>
    for WorthQueryExternalDispatchAdmissionDenial
{
    fn from(refusal: crate::terminal_effect_refusal::WorthQueryTerminalEffectRefusal) -> Self {
        match refusal {
            crate::terminal_effect_refusal::WorthQueryTerminalEffectRefusal::AlreadyCompleted => Self::AlreadyCompleted,
            crate::terminal_effect_refusal::WorthQueryTerminalEffectRefusal::TerminalIndexUnavailable => {
                Self::TerminalIndexUnavailable
            }
        }
    }
}
