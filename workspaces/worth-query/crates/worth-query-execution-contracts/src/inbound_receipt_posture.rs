/// Owner-confirmed state safe for the transport custodian to acknowledge.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WorthQueryInboundReceiptPosture {
    AcceptedPending,
    AlreadyAccepted,
    Performed,
    AlreadyCompleted,
    /// The accepted callback was rejected before performing its completion.
    Rejected,
}
