//! What an application attempt's World publication made live.

use super::WorthQueryPrimaryGraphApplicationAttempt;
use crate::domain_computation::primary_graph::application_attempt::WorthQueryApplicationCommitOutcomeIdentity;
use crate::domain_computation::primary_graph::application_query::derived_view::PredicatePreparationRetirement;
use crate::domain_computation::primary_graph::provider::WorthQueryPrimaryGraphProvider;

pub struct WorthQueryPublishedApplicationCausality {
    outcome_identity: WorthQueryApplicationCommitOutcomeIdentity,
    emitted_effect_count: usize,
}

impl WorthQueryPublishedApplicationCausality {
    pub const fn outcome_identity(&self) -> WorthQueryApplicationCommitOutcomeIdentity {
        self.outcome_identity
    }

    pub const fn emitted_effect_count(&self) -> usize {
        self.emitted_effect_count
    }
}

impl WorthQueryPrimaryGraphApplicationAttempt {
    pub fn publish_group_causality(
        self,
        provider: &WorthQueryPrimaryGraphProvider,
        publication: crate::domain_computation::primary_graph::WorthQueryCommittedProductPublication,
        predicate: Option<crate::domain_computation::primary_graph::application_query::derived_view::PreparedPredicatePublication>,
        group: Option<crate::domain_computation::primary_graph::application_attempt::WorthQueryAdmittedApplicationEmissionBatch>,
        retired: &mut PredicatePreparationRetirement,
    ) -> WorthQueryPublishedApplicationCausality {
        let own_emitted_effect_count = self.effects.emissions().len();
        let (_published, wakes) = provider.enqueue_application_commit_causality(
            self.live_delivery_reservation
                .expect("World publication reserved live causality before owner effects"),
            publication,
            group.unwrap_or_else(|| self.effects.into_emissions()),
            predicate,
        );
        retired.retain_wakes(wakes);
        WorthQueryPublishedApplicationCausality {
            outcome_identity: self.outcome_identity,
            emitted_effect_count: own_emitted_effect_count,
        }
    }
}
