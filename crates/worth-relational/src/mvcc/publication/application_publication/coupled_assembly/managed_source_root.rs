//! Prepare one maintained Source against the live prefix without installing it.
use super::*;
use crate::derived_relation::DerivedRelationReadDenial;
use crate::validation::candidate_source::applied_read::ManagedIndexAppliedSourceRead;
use crate::validation::candidate_source::{
    applied::changed_source_records,
    preparation::{
        invariant_views::invariant_source_views, prepare_source_loan,
        ManagedIndexSourcePreparationInputs, ManagedIndexSourcePreparationOwnerPort as _,
    },
    ManagedIndexSourceAvailability, ManagedIndexSourceChanges,
    ManagedIndexSourcePreparationDenial as Denial,
};
use crate::validation::engine::{
    observation::InvariantObservation, state_view::InvariantStateView,
};
use worth_relational_mutation::internal_port::validation::candidate_source::{
    applied::stage, scope_closure,
};
use worth_relational_mutation::internal_port::validation::custom_rule::work_meter::CustomInvariantWorkMeter;
use worth_relational_storage::internal_port::storage::overlay::access::OverlayStateView;

type Root = (
    Arc<dyn std::any::Any + Send + Sync>,
    ManagedIndexSourceChanges,
);

impl RelationalAuthoredCoupledCandidate<'_> {
    /// Older prefixes can be read through their pin, but only the current
    /// prefix owns the live effect delta needed for an incremental preparation.
    pub(crate) fn prepare_managed_read_root(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        loan: &ManagedIndexAppliedSourceRead<'_>,
    ) -> Result<Option<Root>, Denial> {
        if !self
            .read
            .borrow()
            .as_ref()
            .is_some_and(|current| current.same_applied_read(loan.candidate_pin()))
        {
            return Ok(None);
        }
        let inputs = self.runtime.candidate_validation_inputs();
        let program = loan.program();
        let Some(group) = inputs
            .schema_contract_runtime
            .custom_invariant_registries
            .all_source_groups()
            .iter()
            .find(|group| group.public_programs().iter().any(|entry| entry == program))
        else {
            return Ok(None);
        };
        let Some(interpretation) = loan.read_interpretation(execution)? else {
            return Ok(None);
        };
        let owner = self.runtime.publication_binding();
        let epoch = owner.companion_epoch().map_err(Denial::Registration)?;
        let (_, participant) = epoch
            .active()
            .map_err(Denial::Registration)?
            .ok_or(Denial::MissingParticipant)?;
        let mut result = None;
        stage::prepare(*execution, |budget| {
            let work = CustomInvariantWorkMeter::new(group.maximum_work_units()).with_lease(budget);
            let state = self.mutation.state();
            let selected = self.selected;
            let prior = selected.version_id();
            let before = InvariantStateView::new(&selected, prior);
            let overlay = OverlayStateView::new(&selected, state);
            let after = InvariantStateView::new(&overlay, self.identity.proposed_version_id());
            let observed = InvariantObservation::applied_with_proposal(
                OverlayStateView::new(&selected, state),
                prior,
                Some(self.identity.clone()),
                &self.mutation.outcome.created_entities,
            );
            let runtime = inputs.select(selected.selected().state());
            let records = changed_source_records(
                program,
                &self.mutation.outcome.effect.publication.changed_records,
                &before,
                &after,
            );
            let views = invariant_source_views(
                &runtime, &observed, before, after, *execution, group, &work,
            );
            let closure = scope_closure::discover(
                runtime.selected_registry.registry(),
                program,
                &records,
                &self.mutation.outcome.effect.adjacency.deltas,
                &views.before,
                &views.after,
            )?;
            let scheduled_scopes = std::collections::BTreeSet::from([loan.scope()]);
            let preparation = prepare_source_loan(ManagedIndexSourcePreparationInputs {
                interpretation: &interpretation,
                correspondence: None,
                program,
                closure: &closure,
                scheduled_scopes: &scheduled_scopes,
                views,
                availability: ManagedIndexSourceAvailability::Available,
                home_target: false,
                read_only: true,
            });
            let roots = participant.prepare_managed_source(execution, &preparation)?;
            result = Some(preparation.take_read_root(roots)?);
            execution
                .check_live()
                .map_err(|cause| DerivedRelationReadDenial::Request(cause.into()))?;
            Ok(())
        })?;
        Ok(result)
    }
}
