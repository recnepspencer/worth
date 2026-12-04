#[derive(Clone, Debug, Eq, PartialEq)]
pub enum WorthQueryCompletionProvenance {
    AuthenticatedInbound,
    InstalledTransportCompletion {
        attempt_identity: [u8; 32],
        observation_identity: [u8; 32],
    },
}
