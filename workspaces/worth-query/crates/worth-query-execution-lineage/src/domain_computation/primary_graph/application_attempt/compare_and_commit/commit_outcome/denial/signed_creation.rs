use super::{WorthQueryApplicationCommitDenial, WorthQueryApplicationCommitDenialKind};
use worth_query_execution_contracts::facade::WorthQueryApplicationCommitDenialStage;
impl WorthQueryApplicationCommitDenial {
    pub fn signed_creation_authentication(
        kind: worth_query_admission::facade::authentication_event::WorthQueryAuthenticationEventDenial,
    ) -> Self {
        Self {
            kind: WorthQueryApplicationCommitDenialKind::SignedCreationAuthentication { kind },
            stage: WorthQueryApplicationCommitDenialStage::ProposalBinding,
            detail: None,
            cause: None,
        }
    }
    pub fn signed_entity_immutable() -> Self {
        Self {
            kind: WorthQueryApplicationCommitDenialKind::SignedEntityImmutable,
            stage: WorthQueryApplicationCommitDenialStage::ProposalBinding,
            detail: None,
            cause: None,
        }
    }
}
