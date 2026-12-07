use worth_foundational::JsonCompatibilityLoweringDenial;

use crate::aspect_boundary::StoreAspectNativeDenial;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StoreTerminalProjectionDenial {
    MissingProjectedAspectValue,
    ContractIdentityMismatch,
    EmptyTerminalProjectionDocument,
    EmptyTerminalProjectionDisplayLabel,
    TerminalProjectionRenderingDenied,
    UnsupportedTerminalProjectionValue(&'static str),
    JsonCompatibilityDenied(JsonCompatibilityLoweringDenial),
    StoreAuthorityDenied(StoreAspectNativeDenial),
}
