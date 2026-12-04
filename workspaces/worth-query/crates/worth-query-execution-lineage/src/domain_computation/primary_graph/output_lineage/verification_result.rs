#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ConsumedOutputVerification {
    Current,
    ChangedDirectFact(usize),
    ChangedUpstream,
    /// Native pending state, prior to ordinary driving-policy translation.
    PendingUpstream,
    /// A recorded output witness moved, not merely its input source facts.
    ChangedOutput,
    /// Evidence is from a different or later native source position.
    Unaligned,
}
