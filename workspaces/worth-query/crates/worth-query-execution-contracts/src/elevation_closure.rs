/// Why an approved elevation was closed.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WorthQueryElevationClosureKind {
    /// The elevation was revoked before it expired.
    Revoked,
    /// The elevation reached its expiry.
    Expired,
}
