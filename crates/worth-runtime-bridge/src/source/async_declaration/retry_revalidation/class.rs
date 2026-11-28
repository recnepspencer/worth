#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BridgeAsyncForwardCausalityClass {
    RetryAfterTimeout,
    RevalidationAfterTruthBasisDrift,
    RevalidationAfterPreviewBasisDrift,
}
