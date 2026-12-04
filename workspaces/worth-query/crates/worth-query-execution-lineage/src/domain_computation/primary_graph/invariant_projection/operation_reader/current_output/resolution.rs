use crate::domain_computation::primary_graph::invariant_projection::read_basis::NativeProjectionRead;

use worth_query_declaration::facade::application_query::ApplicationQueryBinding;
use worth_query_declaration::facade::application_query::ApplicationQueryScopeBinding;
use worth_query_declaration::facade::application_schema::ApplicationEntityMarkerIdentity;
use worth_query_installation::facade::ApplicationEntityRef;
use worth_query_installation::facade::ApplicationOperationDecisionReadTarget;
use worth_query_installation::facade::ApplicationSchema;
use worth_query_installation::facade::OperationReads;

#[path = "resolution/applied_absence.rs"]
pub mod applied_absence;
#[path = "resolution/candidate_verification.rs"]
pub mod candidate_verification;
#[path = "resolution/cardinality.rs"]
pub mod cardinality;
pub mod current_identity;
#[path = "resolution/decision_plan_denial.rs"]
pub mod decision_plan_denial;
#[path = "resolution/source_liveness.rs"]
pub mod source_liveness;

mod correspondences;
mod selection_fact;
pub mod verification_denial;
pub mod work_budget;
use cardinality::classify_current_entities;
use cardinality::CurrentOutputCardinality;
use decision_plan_denial::decision_plan_denial;

use super::WorthQueryCurrentOutputDenial;
use super::WorthQueryCurrentOutputDenialKind;
use super::WorthQueryCurrentOutputSelection;
use crate::domain_computation::primary_graph::application_attempt::WorthQueryApplicationObservedFact;
use crate::domain_computation::primary_graph::application_contribution::WorthQueryProducerOutputFamily;
use crate::domain_computation::primary_graph::output_lineage::current_selection::{
    SelectedFamilyFrontier, SelectionAnswer,
};
use crate::domain_computation::primary_graph::WorthQueryApplicationOperationInvariantProjectionReader;
use crate::domain_computation::primary_graph::WorthQueryInvariantEntityIdentity;

impl<'reader, 'runtime, Schema, Operation, const MUTABLE: bool>
    WorthQueryApplicationOperationInvariantProjectionReader<
        'reader,
        'runtime,
        Schema,
        Operation,
        MUTABLE,
    >
where
    Schema: ApplicationSchema,
{
    /// Select the entity `Family` currently outputs for `producer`. Each
    /// recorded correspondence uses its producer binding's declared output role.
    /// For a bound role, native publication order selects its latest head across
    /// bindings sharing the same source partition and entity before verifying
    /// currentness. Equal-position competing settlements are unavailable. An
    /// unbound optional role supplies no entity for this cross-binding join.
    #[allow(clippy::type_complexity)]
    pub fn current_output<Family, Producer>(
        &mut self,

        producer: &WorthQueryInvariantEntityIdentity<Schema, Producer>,
    ) -> Result<
        WorthQueryCurrentOutputSelection<Schema, Family::Entity>,
        WorthQueryCurrentOutputDenial,
    >
    where
        Family: WorthQueryProducerOutputFamily<Schema>,
        Family::Source: ApplicationQueryBinding<Schema>,
        <Family::Source as ApplicationQueryBinding<Schema>>::ScopeBinding:
            ApplicationQueryScopeBinding<Schema, Scope = Producer>,
        Producer: ApplicationEntityMarkerIdentity<Schema> + OperationReads<Operation> + 'static,
        Family::Entity: OperationReads<Operation>,
    {
        let execution = self.reader.execution;
        let subject = Family::IDENTITY;
        self.require_decision_entity(
            producer,
            ApplicationEntityRef::from_schema_identifier(Producer::IDENTIFIER),
        )
        .map_err(|denial| decision_plan_denial(denial.kind(), Family::IDENTITY))?;
        // A refusal can exit before the selection fact is available.
        self.decision_facts.record_unkeyed_read();
        self.admit_decision_target(&ApplicationOperationDecisionReadTarget::Entity {
            entity: <Family::Entity as ApplicationEntityMarkerIdentity<Schema>>::IDENTIFIER
                .to_owned(),
        })
        .map_err(|_| {
            WorthQueryCurrentOutputDenial::new(
                WorthQueryCurrentOutputDenialKind::UndeclaredDecisionTarget,
                subject,
            )
        })?;
        if !self.current_source_is_live(execution, producer)? {
            self.retain_current_selection::<Family, Producer>(
                producer,
                SelectionAnswer::ObsoleteSource,
                None,
            )?;
            return Ok(WorthQueryCurrentOutputSelection::ObsoleteSource);
        }
        let mut replaced = Vec::new();
        let mut entities = Vec::new();
        if let Some(pin) = self.reader.native.applied_pin() {
            let access = self.source_query.ok_or_else(|| {
                WorthQueryCurrentOutputDenial::new(
                    WorthQueryCurrentOutputDenialKind::OutputUnavailable,
                    subject,
                )
            })?;
            let selected = access.applied_outputs(
                execution,
                self.binding_identity,
                Family::IDENTITY,
                producer.entity_id(),
                pin,
            )?;
            replaced = selected.replaced;
            for evidence in selected.outputs {
                entities.push(evidence.applied().expect("appended selection").entity());
                if !self.reader.applied_consumptions.contains(&evidence) {
                    self.reader.applied_consumptions.push(evidence);
                }
            }
        }
        if self.read_applied_absence::<Family>(producer.entity_id())? {
            let partition = self
                .reader
                .selected_source_partition_identity
                .ok_or_else(|| {
                    WorthQueryCurrentOutputDenial::new(
                        WorthQueryCurrentOutputDenialKind::OutputUnavailable,
                        subject,
                    )
                })?;
            replaced.push((None, partition));
        }
        // A current output the applied overlay supplied makes stale committed
        // heads tolerable, as a current committed head does.
        let applied = !entities.is_empty();
        // Output lineage has no address a commit's touches lower to.
        self.reader.native.untracked();
        let committed = match &self.reader.native {
            NativeProjectionRead::Committed(native, _) => Some(*native),
            NativeProjectionRead::Applied { .. } => None,
        };
        let selected = if let Some(native) = committed {
            self.current_correspondences::<Family, Producer>(
                execution, producer, native, &replaced, applied,
            )?
        } else {
            let access = self.source_query.ok_or_else(|| {
                WorthQueryCurrentOutputDenial::new(
                    WorthQueryCurrentOutputDenialKind::OutputUnavailable,
                    subject,
                )
            })?;
            let mut result = None;
            access.with_committed_runtime_dyn(execution, &mut |native| {
                result = Some(self.current_correspondences::<Family, Producer>(
                    execution, producer, native, &replaced, applied,
                ));
            });
            result.expect("committed runtime callback ran")?
        };
        for certified in selected.correspondences {
            let (correspondence, output_role) = certified.pair();
            self.charge_current_output_work(1, &output_role)?;
            self.reader.work.record_output_lineage_role_lookup();
            let entity = correspondence
                .current_entity_for_role::<Family::Entity>(&output_role)
                .map_err(|_| {
                    WorthQueryCurrentOutputDenial::new(
                        WorthQueryCurrentOutputDenialKind::EntityMismatch,
                        output_role.as_str(),
                    )
                })?;
            if let Some(entity) = entity {
                entities.push(entity);
            }
        }
        let (selection, answer) = match classify_current_entities(entities) {
            CurrentOutputCardinality::Missing => (
                WorthQueryCurrentOutputSelection::Missing,
                SelectionAnswer::Missing,
            ),
            CurrentOutputCardinality::Unique(entity) => (
                WorthQueryCurrentOutputSelection::Unique(
                    self.live_current_identity::<Family::Entity>(execution, subject, entity)?,
                ),
                SelectionAnswer::Unique(entity),
            ),
            CurrentOutputCardinality::Ambiguous(entities) => (
                WorthQueryCurrentOutputSelection::Ambiguous(
                    entities
                        .iter()
                        .map(|entity| {
                            self.live_current_identity::<Family::Entity>(
                                execution, subject, *entity,
                            )
                        })
                        .collect::<Result<Vec<_>, _>>()?,
                ),
                SelectionAnswer::Ambiguous(entities),
            ),
        };
        self.retain_current_selection::<Family, Producer>(
            producer,
            answer,
            Some(selected.frontier),
        )?;
        Ok(selection)
    }
}
