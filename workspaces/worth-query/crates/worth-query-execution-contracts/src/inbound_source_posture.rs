/// Admission state of one installed inbound source within this runtime.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WorthQueryInboundSourcePosture {
    Active,
    Retired,
    Revoked,
    /// A requested control has no proven physical fate yet; consumption is fenced.
    ControlPending,
}
