/// Canonical request-fingerprint fields of one physical mutation request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StorePhysicalMutationRequestCanonicalFields {
    pub store: [u8; 16],
    pub durability_policy: [u8; 32],
    pub scope_family: u8,
    pub scope_identity: [u8; 32],
    pub payload: [u8; 32],
    pub durability_request: u8,
    pub operation_family: u8,
}
