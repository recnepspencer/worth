//! Read-only retained Native writer attribution on a performed receipt.
use super::CommitPublication;
use worth_relational_branch::internal_port::history::data::canonical_commit_envelope::CanonicalCommitEnvelopeBodyFieldsPort as _;

impl CommitPublication {
    /// Original applied source effects, before synchronous producers appended
    /// their actual writes. This is descriptive receipt custody, never a grant.
    pub fn authored_source_effects(
        &self,
    ) -> Option<
        &crate::mvcc::publication::application_publication::RelationalCoupledAuthoredSourceEffects,
    > {
        self.source_effects.as_ref()
    }
}

impl CommitPublication {
    /// The records named by a coupled settlement, in ascending order.
    /// Descriptive receipt data, never authority.
    pub fn coupled_settlement_sources(
        &self,
    ) -> Option<&[worth_relational_contracts::internal_port::identity::data::record_ids::EntityId]>
    {
        self.envelope
            .owner_coupled_authored_publication()
            .as_ref()?
            .sources
            .settlement_sources()
    }

    /// The actual sources of a coupled ordinary Edit, prefix first and then
    /// every consumed stage in apply order. Corrective prefixes retain their
    /// genuine event instead. Descriptive receipt data, never authority.
    pub fn coupled_authored_stage_sources(
        &self,
    ) -> Option<&[worth_relational_contracts::internal_port::identity::data::record_ids::EntityId]>
    {
        (*self.envelope.owner_coupled_authored_publication())
            .as_ref()?
            .sources
            .edit_sources()
    }
}
