//! Request-funded preparation of deterministic, atomic aggregate consequences.
use crate::contracts::schema::data::relation_integrity::aggregate::source::AggregateIdentitySourceOwnerPort as _;
use crate::contracts::schema::data::RelationalSchemaRegistryFieldsPort as _;
use crate::contracts::transactions::data::intents::mutation_intent::{
    MutationIntent, MutationIntentOwnerPort as _,
};
use worth_execution::{ChargedBytes, ExecutionMemoryReservation};

use crate::contracts::history::data::coordinates::CommitId;
use crate::contracts::identity::data::primitives::VersionId;
use crate::contracts::transactions::data::outcomes::plan_artifacts::{
    AuthoritativeApplyPlan, MergedCommitPlan,
};
use crate::contracts::transactions::data::outcomes::transaction_commit_error::TransactionCommitError;
use crate::contracts::transactions::data::primitives::TransactionId;
use crate::validation::engine::state_view::InvariantStateView;
use worth_foundational::facade::AggregateDefinitionIdentity;
use worth_relational_branch::internal_port::branch::root::schema::RelationalBranchRootSchemaAuthority;
use worth_relational_branch::internal_port::branch::selected_read::SelectedRelationalBranchRead;
use worth_relational_storage::internal_port::storage::overlay::access::OverlayStateView;
use worth_relational_storage::internal_port::storage::overlay::working_state::WorkingState;

use super::changes::AggregateChanges;
pub(super) use super::funding::{AggregateWork, BuildResult, PlanDenial};
use super::projection::{AggregateProjection, DefinitionProjection, ProjectionData};
use super::{cohorts, consequence_plan};
use cohorts::{Cohorts, TouchedAggregatePartitionFact};
use std::sync::Arc;
pub mod derived_laws;

/// What preparation reads of the business commands.
#[derive(Clone, Copy)]
pub(super) enum BusinessPlan<'a> {
    /// A commit's whole business plan; its consequence admission copies it.
    Commands(&'a MergedCommitPlan),
    /// A candidate pin read. The projection comes from the applied effect and
    /// depends on the commands only through this transaction id. The caller
    /// keeps the projection and never the consequence plan built from it.
    Transaction(TransactionId),
}
impl BusinessPlan<'_> {
    fn transaction_id(self) -> TransactionId {
        match self {
            Self::Commands(plan) => plan.transaction_id,
            Self::Transaction(id) => id,
        }
    }
    fn intents(&self) -> &[MutationIntent] {
        match self {
            Self::Commands(plan) => &plan.merged_intents,
            Self::Transaction(_) => &[],
        }
    }
}

pub struct AggregateAdmission {
    pub plan: MergedCommitPlan,
    _retention: Option<Arc<ExecutionMemoryReservation>>,
    pub(super) storage_retention: Option<ExecutionMemoryReservation>,
}
pub struct PreparedConsequences {
    pub apply: AuthoritativeApplyPlan<'static>,
    pub(crate) demands: consequence_plan::RecordDemands,
    pub admission: AggregateAdmission,
}
/// Retained mutation facts shared across publication preparation and settlement.
#[derive(Clone, Debug, Default)]
pub struct TouchedAggregatePartitions(Option<Arc<PartitionFacts>>);

#[derive(Debug)]
struct PartitionFacts {
    facts: Vec<TouchedAggregatePartitionFact>,
    _retention: Option<Arc<ExecutionMemoryReservation>>,
}

impl TouchedAggregatePartitions {
    pub fn facts(&self) -> &[TouchedAggregatePartitionFact] {
        self.0.as_ref().map_or(&[], |facts| facts.facts.as_slice())
    }
}

pub(super) struct PreparedAggregateArtifact {
    pub(super) facts: TouchedAggregatePartitions,
    pub(super) projection: Arc<AggregateProjection>,
    pub(super) consequences: Option<PreparedConsequences>,
    pub(super) reads: super::AggregateReadObservations,
}
struct PreparedValue {
    facts: Vec<TouchedAggregatePartitionFact>,
    apply: AuthoritativeApplyPlan<'static>,
    demands: consequence_plan::RecordDemands,
    admission: MergedCommitPlan,
    projection: ProjectionData,
    source_bytes: u64,
    controls: u64,
}
impl ChargedBytes for PreparedValue {
    fn additional_charged_bytes(&self) -> u64 {
        let backing = (self.apply.owned_intent_capacity()
            + self.admission.merged_intents.capacity()) as u64
            * std::mem::size_of::<
                crate::contracts::transactions::data::intents::mutation_intent::MutationIntent,
            >() as u64;
        self.apply
            .merged_intents
            .iter()
            .chain(&self.admission.merged_intents)
            .fold(
                self.demands
                    .owned_bytes()
                    .saturating_add(backing)
                    .saturating_add(self.projection.owned_bytes())
                    .saturating_add(self.source_bytes)
                    .saturating_add(self.facts.iter().map(TouchedAggregatePartitionFact::retained_bytes).sum::<u64>())
                    .saturating_add(self.facts.capacity() as u64 * super::retention_extent::vector_entry::<TouchedAggregatePartitionFact>())
                    .saturating_add(self.controls),
                |bytes, intent| bytes.saturating_add(intent.owned_allocation_capacity_bytes()),
            )
    }
}

pub(super) fn prepare(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    budget: Option<&crate::contracts::execution::request_work::RequestWorkBudget>,
    authority: &RelationalBranchRootSchemaAuthority,
    selected: &SelectedRelationalBranchRead<'_>,
    working: &WorkingState,
    business: BusinessPlan<'_>,
    effect: &AggregateChanges,
    version: VersionId,
    occurrence: CommitId,
) -> Result<PreparedAggregateArtifact, TransactionCommitError> {
    let before = InvariantStateView::new(selected, selected.version_id());
    let overlay = OverlayStateView::new(selected, working);
    let after = InvariantStateView::new(&overlay, version);
    let (value, retention, reads) = super::funding::run_observed(execution, budget, |work| {
        // Canonical derived laws are independent of aggregate registrations and
        // must name their real source failure before any identity allocation.
        derived_laws::validate(
            authority.registry(),
            &before,
            &after,
            &effect.adjacency,
            &effect.records,
            effect.has_entity_deletions,
            derived_laws::LawStage::Business,
            work,
        )?;
        let mut plan = consequence_plan::ConsequencePlan::default();
        let mut projection = ProjectionData::default();
        let mut facts = Vec::new();
        let source_bytes = effect.retained_bytes();
        let controls = super::retention_extent::arc_backing::<AggregateProjection>()
            + super::retention_extent::arc_backing::<ExecutionMemoryReservation>();
        work.retain(source_bytes.saturating_add(controls))?;
        for contract in (*authority.registry().owner_relation_kinds())
            .values()
            .filter_map(|kind| kind.relation_integrity.aggregate_identity.as_ref())
        {
            work.checkpoint(1)?;
            work.retain(
                super::retention_extent::tree_entry::<
                    AggregateDefinitionIdentity,
                    DefinitionProjection,
                >()
                .saturating_add(contract.source.owned_bytes()),
            )?;
            let changed = match cohorts::collect(
                execution,
                contract,
                authority.registry(),
                &before,
                &after,
                effect,
                work,
            )? {
                Some(Cohorts::Unnamed(cohorts)) => Some(consequence_plan::append(
                    &mut plan,
                    contract,
                    authority.registry(),
                    occurrence,
                    cohorts,
                    &after,
                    work,
                )?),
                Some(Cohorts::Named(fact)) => {
                    if facts.is_empty() {
                        work.retain(super::retention_extent::arc_backing::<PartitionFacts>())?;
                    }
                    work.retain(
                        super::retention_extent::vector_entry::<TouchedAggregatePartitionFact>()
                            + fact.scheme().id().as_str().len() as u64,
                    )?;
                    facts.push(fact);
                    None
                }
                None => None,
            };
            projection.definitions.insert(
                contract.definition,
                DefinitionProjection {
                    contract: contract.clone(),
                    changed,
                },
            );
        }
        if plan.intents.is_empty() {
            return Ok(PreparedValue {
                facts,
                apply: AuthoritativeApplyPlan {
                    transaction_id: business.transaction_id(),
                    version_id: version,
                    merged_intents: std::borrow::Cow::Owned(Vec::new()),
                },
                demands: plan.demands,
                projection,
                source_bytes,
                controls,
                admission: MergedCommitPlan {
                    transaction_id: business.transaction_id(),
                    merged_intents: Vec::new(),
                },
            });
        }
        let count = business
            .intents()
            .len()
            .checked_add(plan.intents.len())
            .ok_or(worth_execution::MapKernelFailure::ResultCapacityExceeded)?;
        work.retain(
            (count as u64)
                .checked_mul(std::mem::size_of::<
                    crate::contracts::transactions::data::intents::mutation_intent::MutationIntent,
                >() as u64)
                .ok_or(worth_execution::MapKernelFailure::ResultCapacityExceeded)?,
        )?;
        let mut admission = MergedCommitPlan {
            transaction_id: business.transaction_id(),
            merged_intents: Vec::new(),
        };
        admission
            .merged_intents
            .try_reserve_exact(count)
            .map_err(|_| worth_execution::MapKernelFailure::ResultCapacityExceeded)?;
        for intent in business.intents() {
            let bytes = intent.owned_allocation_capacity_bytes();
            work.checkpoint(bytes.saturating_add(1))?;
            work.retain(bytes)?;
            admission.merged_intents.push(intent.clone());
        }
        for intent in &plan.intents {
            work.retain(intent.owned_allocation_capacity_bytes())?;
            admission.merged_intents.push(intent.clone());
        }
        Ok(PreparedValue {
            facts,
            apply: AuthoritativeApplyPlan {
                transaction_id: business.transaction_id(),
                version_id: version,
                merged_intents: std::borrow::Cow::Owned(plan.intents),
            },
            demands: plan.demands,
            admission,
            projection,
            source_bytes,
            controls,
        })
    })?;
    let retention = retention.map(Arc::new);
    let projection = Arc::new(AggregateProjection {
        data: value.projection,
        _retention: retention.clone(),
    });
    let facts = TouchedAggregatePartitions((!value.facts.is_empty()).then(|| {
        Arc::new(PartitionFacts {
            facts: value.facts,
            _retention: retention.clone(),
        })
    }));
    let consequences = (!value.apply.merged_intents.is_empty()).then(|| PreparedConsequences {
        apply: value.apply,
        demands: value.demands,
        admission: AggregateAdmission {
            plan: value.admission,
            _retention: retention,
            storage_retention: None,
        },
    });
    Ok(PreparedAggregateArtifact {
        facts,
        projection,
        consequences,
        reads,
    })
}
