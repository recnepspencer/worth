use worth_foundational::facade::SecretCustodyDenial;

use super::WorthQueryAbilityEligibilityDenial;

#[derive(Debug)]
pub enum SecretRevealDenial {
    AccessDenied,
    Authorization(WorthQueryAbilityEligibilityDenial),
    ReadUnavailable,
    Execution(worth_query_execution_contracts::facade::WorthQueryAdvancementDenial),
    Custody(SecretCustodyDenial),
}
