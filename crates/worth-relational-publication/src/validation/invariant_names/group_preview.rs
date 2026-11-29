//! The proposal's Native group claims and automatic partition transitions.

use super::{contracts, naming_basis_current, Denial, PendingCommitNames, ProposalNameInputs};
use contracts::validation::data::custom_rule::access_denial::CustomInvariantAccessDenial;
use worth_relational_lineage::internal_port::lineage::access::invariant_group_names::PendingGroupNames;
use worth_relational_lineage::internal_port::lineage::access::name_observation_view::PersistentNameObservationView;
use worth_relational_lineage::internal_port::lineage::tiered::NamingReadScope;
use worth_relational_lineage::internal_port::runtime::state::subsystems::lineage::naming_basis_binding::BranchNamingBasisGuard;
use worth_relational_mutation::internal_port::validation::custom_rule::CustomInvariantReadBudget;

impl ProposalNameInputs<'_> {
    pub(super) fn group_preview(
        &self,
        basis: &BranchNamingBasisGuard<'_>,
        scope: &NamingReadScope<'_>,
        committed: Option<PersistentNameObservationView<'_>>,
        pending: &PendingCommitNames,
        budget: Option<&CustomInvariantReadBudget<'_>>,
        admit: &dyn Fn(u64, u64) -> Result<(), CustomInvariantAccessDenial>,
    ) -> Result<PendingGroupNames, Denial> {
        if !naming_basis_current(basis.latest_basis_commit(), self.basis) {
            return Err(Denial::StaleBasis);
        }
        let claims = self
            .naming_plan
            .map_or(&[][..], |plan| plan.groups.as_slice());
        let facts = match self.aggregate {
            Some(source) => source
                .name_preview_facts(budget.ok_or(Denial::Unavailable)?)
                .map_err(|error| Denial::GroupPreview(Box::new(error)))?,
            None => self.outcome.effect.publication.aggregate_partitions.clone(),
        };
        if claims.is_empty() && facts.facts().is_empty() && !pending.changes_record_names() {
            return Ok(PendingGroupNames::default());
        }
        // Preparation builds the touched partitions, while reads of retained
        // groups and member rows pay for each probe or visited row separately.
        for claim in claims {
            let groups = claim.groups.len().saturating_add(claim.dissolved.len()) as u64;
            scope
                .checkpoint(groups, groups.saturating_mul(1024))
                .map_err(Denial::Access)?;
            for members in &claim.groups {
                let width = members.len() as u64;
                scope
                    .checkpoint(width, width.saturating_mul(512))
                    .map_err(Denial::Access)?;
            }
        }
        for fact in facts.facts() {
            for members in fact.prior().iter().chain(fact.proposed()) {
                let width = members.len() as u64;
                scope
                    .checkpoint(1 + width, 512 + width.saturating_mul(512))
                    .map_err(Denial::Access)?;
            }
        }
        let commit = self.receipt();
        let transitions = crate::authority::commit::group_finalization::preview_commit_groups(
            &commit, claims, &facts, None, basis, scope, pending,
        )
        .map_err(|error| Denial::GroupPreview(Box::new(error)))?;
        PendingGroupNames::from_transitions(committed, &transitions, admit).map_err(Denial::Access)
    }
}
