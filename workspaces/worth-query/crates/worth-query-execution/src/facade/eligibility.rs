//! Fact-free "who may act?" vocabulary: verdicts read from the installed
//! policy decision admission uses, with no decision fact minted.
pub use worth_query_execution_query::facade::domain_computation::authorization::eligibility::{
    role_authority, WorthQueryAuthority, WorthQueryAuthorityEntry, WorthQueryAuthorityInventory,
    WorthQueryAuthorityPath, WorthQueryAuthorityQuestion, WorthQueryAuthorityVerdict,
};
pub use worth_query_execution_query::facade::domain_computation::authorization::eligibility::{
    SecretRevealDenial, WorthQueryAbilityEligibility, WorthQueryAbilityEligibilityDenial,
    WorthQueryAbilityKey, WorthQueryAccessibleScopePage, WorthQueryEligibilityBasis,
    WorthQueryEligibilityQuestion, WorthQueryScopeEligibilityBatch,
    WorthQueryScopeEligibilityQuestion,
};
pub use worth_query_execution_query::facade::domain_computation::authorization::eligibility::{
    WorthQueryCapabilityEligibility, WorthQueryCapabilityEligibilityQuestion,
    WorthQueryCapabilityKey,
};
