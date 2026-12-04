/// The attempt contacted the external owner and its effect remains unknown.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum QueryDispatchUnresolvedCause {
    Timeout,
    Disconnect,
    LostResponse,
    DuplicatedAcknowledgement,
    UnsupportedProtocolVersion,
    UnknownProviderOutcome,
    ObservationDerivationDenied,
}
