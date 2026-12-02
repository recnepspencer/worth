//! Keep installed emergency-elevation lifecycle facts on their originating branch.

use std::collections::{BTreeMap, BTreeSet};

use worth_execution::ExecutionRequest;
use worth_foundational::facade::{
    AspectValue, AuthoritativeRecordAspectState, ContractValidatedAspectValueView,
};
use worth_merge_algebra::rebac_merge_gate::{
    carries_emergency_elevation, reject_emergency_elevation,
};
use worth_query_execution_attempt::facade::ports::PrimaryGraphProviderInternalPort as _;
use worth_query_execution_lineage::facade::ports::PrimaryGraphIntegrationHandleInternalPort as _;
use worth_query_execution_query::facade::ports::ApplicationRuntimeCoreInternalPort as _;
use worth_query_installation::facade::ApplicationSchema;
use worth_relational::facade::identity::KindId;
use worth_runtime_world::facade::{ProductBranchObservation, RetainedCommitRange};

use super::derived_touches::DerivedTouches;
use super::disclosure::Projection;
use super::policies::FieldRef;
use super::regions::{CommitTouches, MergeRegions, TouchReader};
use super::{Denial, WorthQueryPrimaryGraphApplicationRuntime};
use crate::domain_computation::primary_graph::home_world_management::home_world_ports;

#[derive(Default)]
pub(super) struct ElevationKinds {
    entities: BTreeSet<KindId>,
    relations: BTreeSet<KindId>,
    review_types: BTreeMap<KindId, Vec<(FieldRef, AspectValue)>>,
    review_relations: BTreeSet<KindId>,
}

impl ElevationKinds {
    pub(super) fn installed<Schema>(
        application: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
    ) -> Self {
        let mut kinds = Self::default();
        let authorization = application.inner.runtime.authorization_ref();
        for elevation in authorization
            .capability_plans()
            .filter_map(|(_, plan)| plan.elevation().as_ref())
        {
            let lifecycle = &elevation.lifecycle;
            kinds.entities.insert(elevation.elevation_kind);
            let field = FieldRef::of(&lifecycle.review_type)
                .expect("installed review discriminator names a direct field");
            kinds
                .review_types
                .entry(lifecycle.review_kind)
                .or_default()
                .push((field, lifecycle.review_type_value.clone()));
            kinds
                .review_relations
                .extend([lifecycle.review_scope_relation, lifecycle.reviewer_relation]);
            kinds.relations.extend([
                lifecycle.requester_relation,
                lifecycle.approver_relation,
                lifecycle.grant_relation,
                lifecycle.review_relation,
            ]);
            kinds.relations.extend(lifecycle.resource_relation);
        }
        kinds
    }

    /// A shared review kind needs the discriminator from an exact record.
    pub(super) fn entity_by_kind(&self, kind: KindId) -> Option<bool> {
        (!self.review_types.contains_key(&kind) || self.entities.contains(&kind))
            .then(|| self.entities.contains(&kind))
    }

    /// Shared review links are classified by their review endpoint.
    pub(super) fn relation_by_kind(&self, kind: KindId) -> Option<bool> {
        (!self.review_relations.contains(&kind) || self.relations.contains(&kind))
            .then(|| self.relations.contains(&kind))
    }

    pub(super) fn entity(
        &self,
        kind: KindId,
        state: Option<&AuthoritativeRecordAspectState>,
    ) -> bool {
        let discriminators = self.review_types.get(&kind);
        let matches_review_type = discriminators.is_some_and(|types| {
            types.iter().any(|(field, expected)| {
                state
                    .and_then(|state| state.aspects().get(&field.aspect))
                    .is_some_and(|value| match value.view() {
                        ContractValidatedAspectValueView::Struct(held) => held
                            .fields()
                            .any(|(key, value)| *key == field.field && value == expected),
                        _ => false,
                    })
            })
        });
        carries_emergency_elevation(
            self.entities.contains(&kind),
            discriminators.is_some(),
            matches_review_type,
        )
    }

    fn is_empty(&self) -> bool {
        self.entities.is_empty()
    }

    pub(super) fn check_ranges<Schema: ApplicationSchema>(
        &self,
        application: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
        execution: &ExecutionRequest<'_, '_>,
        ranges: &[RetainedCommitRange],
    ) -> Result<(), Denial> {
        if self.is_empty() {
            return Ok(());
        }
        let graph = application.inner.runtime.primary_provider_ref().graph_ref();
        let layout = graph.layout_ref();
        graph.with_runtime(execution, |runtime| {
            let reader = TouchReader {
                runtime,
                execution,
                layout: &layout,
                shown: &Projection::Within {
                    declared: BTreeSet::new(),
                    reach: None,
                },
                elevation: self,
                guard_transfer: true,
                derived: DerivedTouches::Refused,
            };
            let mut touches = CommitTouches::default();
            for range in ranges {
                refuse_transfer(touches.read(reader, range)?.emergency_elevation)?;
            }
            Ok(())
        })
    }
}

pub(super) fn refuse_transfer(carries_elevation: bool) -> Result<(), Denial> {
    if reject_emergency_elevation(carries_elevation) {
        return Err(Denial::EmergencyElevationCannotPersist);
    }
    Ok(())
}

/// A root switch carries the candidate's history into service without writing a merge commit.
pub(crate) fn check_root_advance<Schema: ApplicationSchema>(
    application: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
    execution: &ExecutionRequest<'_, '_>,
    root: &ProductBranchObservation,
    candidate: &ProductBranchObservation,
) -> Result<(), Denial> {
    let kinds = ElevationKinds::installed(application);
    if kinds.is_empty() {
        return Ok(());
    }
    let port = home_world_ports(application).branch_port();
    let regions = MergeRegions::find(&port, execution, root, candidate)?;
    kinds.check_ranges(application, execution, regions.source_ranges())
}
