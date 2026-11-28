#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub enum BridgeExecutionPolicyClass {
    #[default]
    DeterministicCanonical,
    Optimized,
}
