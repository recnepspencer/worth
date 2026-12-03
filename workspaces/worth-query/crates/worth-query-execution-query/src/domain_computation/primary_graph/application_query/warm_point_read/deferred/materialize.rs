//! On-demand materialization of `ObservedSource`, `ObservedResultSet`,
//! `RequestAffinity`, `AccessReceipt`, and `ApplicationQueryObservation` from
//! the immutable facts captured during a standing warm point read.
use std::marker::PhantomData;
use std::sync::Arc;
use worth_execution::{ExecutionAllocationPolicy, ExecutionArrayBuilder};
use worth_query_admission::facade::application_query::WorthQueryApplicationQueryLane;
use worth_query_execution_attempt::facade::ports::ObservedResultSetInternalPort as _;
use worth_query_execution_lineage::facade::{
    ports::{ObservedSourceInternalPort as _, ObservedSourceParts},
    primary_graph::{WorthQueryPrincipalResolutionMode, WorthQueryResolvedEntity},
};
use worth_relational::facade::branch::RelationalBranchRetentionTerminalOutcome;

use super::{MaterializedStandingDisclosure, StandingPointReadDeferred};
use crate::domain_computation::{
    primary_graph::{
        application_query::{
            access_receipt::{
                WorthQueryApplicationQueryAccessReceipt,
                WorthQueryApplicationQueryAccessReceiptParts,
            },
            admitted_result::WorthQueryApplicationQueryRequestAffinity,
            observed_source::{
                WorthQueryObservedFieldRevision, WorthQueryObservedResultSet,
                WorthQueryObservedRootSelection, WorthQueryObservedSource,
                WorthQueryObservedSourceFootprint, WorthQueryRetainedObservedParameters,
            },
            read_execution::tree_materialization::source_footprint::normalize_source_footprint,
            resource_lifecycle::{
                WorthQueryApplicationBasisIdentity, WorthQueryApplicationBasisReleaseOutcome,
                WorthQueryApplicationBasisReleaseReceipt,
                WorthQueryApplicationBasisSelectionIdentity,
            },
            WorthQueryApplicationAuthorizationWorkEvidence,
            WorthQueryApplicationQueryBasisPosture, WorthQueryApplicationQueryConsistency,
            WorthQueryApplicationQueryFreshness,
        },
        causal_inspection::WorthQueryApplicationQueryObservation,
        entity_resolution::WorthQueryEntityResolutionSubject,
        read_observation::WorthQueryInvariantProjectionWork,
        source_facts::SourceFacts,
    },
    provider_session::WorthQueryObservedGraphReadWork,
};

pub(super) fn build_materialized<Query>(
    deferred: &StandingPointReadDeferred<Query>,
) -> MaterializedStandingDisclosure<Query> {
    let entry = &deferred.entry;
    let basis_identity = WorthQueryApplicationBasisIdentity::new(
        deferred.runtime_instance_id,
        (*entry.plan.branch_arc).clone(),
        deferred.snapshot_id,
        (*deferred.basis_descriptor).clone(),
        WorthQueryApplicationBasisSelectionIdentity::Product((*deferred.product_selection).clone()),
    );
    let resolved = WorthQueryResolvedEntity::from_standing_lookup(
        &entry.plan.resolution_context,
        &entry.plan.scope_field_layout,
        WorthQueryEntityResolutionSubject::new(
            entry.plan.scope_entity_name.as_ref(),
            deferred.encoded_scope.clone(),
            WorthQueryPrincipalResolutionMode::Ordinary,
        ),
        deferred.entity_id,
        deferred.lookup_generation,
        deferred.lookup_examined,
    );
    let scope_selector = resolved
        .into_application_identity::<(), ()>()
        .retain_scope_selector();

    let mut aspects = Vec::with_capacity(entry.plan.projection_fields.len());
    for ((field, contract_revision), native_revision) in entry
        .plan
        .projection_fields
        .iter()
        .zip(entry.plan.projection_contract_revisions.iter())
        .zip(deferred.field_revisions.as_slice().iter())
    {
        aspects.push(WorthQueryObservedFieldRevision {
            entity: deferred.entity_id,
            entity_name: field.entity().to_owned(),
            aspect: field.aspect_key().clone(),
            field: field.field_key().clone(),
            contract_revision: *contract_revision,
            native_revision: *native_revision,
        });
    }
    let root_selection = Arc::new(WorthQueryObservedRootSelection::new(
        SourceFacts {
            entities: vec![deferred.entity_id],
            aspects: Vec::new(),
            adjacencies: Vec::new(),
            walks: None,
            derived: None,
            allocation: None,
        },
        None,
    ));
    let mut row_footprint = WorthQueryObservedSourceFootprint {
        root: deferred.entity_id,
        complete: true,
        entities: vec![deferred.entity_id],
        aspects,
        adjacencies: Vec::new(),
        relation_fields: Vec::new(),
        member_groups: Vec::new(),
        root_selection: Some(Arc::clone(&root_selection)),
    };
    normalize_source_footprint(&mut row_footprint);
    let result_set_footprint = WorthQueryObservedSourceFootprint {
        root: deferred.entity_id,
        complete: true,
        entities: Vec::new(),
        aspects: Vec::new(),
        adjacencies: Vec::new(),
        relation_fields: Vec::new(),
        member_groups: Vec::new(),
        root_selection: Some(root_selection),
    };
    let parameter_binding_identity = *entry.plan.admitted_parameters.identity();
    let mut eq = |left: &WorthQueryObservedSourceFootprint,
                  right: &WorthQueryObservedSourceFootprint| Ok(left == right);
    let row_meaning = deferred
        .registry
        .intern_compared(
            entry.plan.query_identity.as_bytes(),
            parameter_binding_identity.bytes(),
            row_footprint,
            basis_identity.selection(),
            &mut eq,
        )
        .expect("unmetered standing source interning cannot fail")
        .expect("source identity registry has capacity");
    let result_set_meaning = deferred
        .registry
        .intern_result_set_compared(
            entry.plan.query_identity.as_bytes(),
            parameter_binding_identity.bytes(),
            result_set_footprint,
            basis_identity.selection(),
            &mut eq,
        )
        .expect("unmetered standing result-set interning cannot fail")
        .expect("source identity registry has capacity");
    let mut array =
        ExecutionArrayBuilder::allocate(1, ExecutionAllocationPolicy::SystemAllocation)
            .expect("system allocation for single row meaning");
    array
        .push(Arc::clone(&row_meaning))
        .expect("single row meaning fits capacity");
    let row_meanings = array
        .seal()
        .expect("single row meaning seals under system allocation");
    let source_parameters = Arc::new(WorthQueryRetainedObservedParameters::new(
        entry.plan.admitted_parameters.clone(),
        entry.plan.binding_observation.clone(),
        row_meanings,
        deferred.original_producer.clone(),
        None,
    ));
    let observed_sources = vec![WorthQueryObservedSource::from_parts(ObservedSourceParts {
        expression_context: None,
        runtime_authority: deferred.runtime_authority,
        schema_binding: entry.facts.schema_binding.clone(),
        query_identity: entry.plan.query_identity.clone(),
        parameter_binding_identity,
        parameters: Arc::clone(&source_parameters),
        query_identifier: Arc::clone(&entry.plan.query_identifier),
        branch: Arc::clone(&entry.plan.branch_arc),
        selection: basis_identity.selection().clone(),
        model_root: deferred.entity_id,
        source_meaning: row_meaning,
        invocation_managed_source: None,
        invocation_source_authorization: None,
        scope_selector: Arc::clone(&scope_selector),
        _marker: PhantomData,
    })];
    let result_set_source = WorthQueryObservedSource::from_parts(ObservedSourceParts {
        expression_context: None,
        runtime_authority: deferred.runtime_authority,
        schema_binding: entry.facts.schema_binding.clone(),
        query_identity: entry.plan.query_identity.clone(),
        parameter_binding_identity,
        parameters: source_parameters,
        query_identifier: Arc::clone(&entry.plan.query_identifier),
        branch: Arc::clone(&entry.plan.branch_arc),
        selection: basis_identity.selection().clone(),
        model_root: deferred.entity_id,
        source_meaning: result_set_meaning,
        invocation_managed_source: None,
        invocation_source_authorization: None,
        scope_selector,
        _marker: PhantomData,
    });
    let observation = WorthQueryApplicationQueryObservation {
        source: result_set_source.retyped(),
        basis: basis_identity.clone(),
        result_count: 1,
    };
    let result_set_observation = WorthQueryObservedResultSet::from_source(result_set_source);
    let basis_release = WorthQueryApplicationBasisReleaseReceipt::new(
        basis_identity.clone(),
        WorthQueryApplicationBasisReleaseOutcome::NativeResourcesReleased {
            snapshot_released: true,
            relational_retention: RelationalBranchRetentionTerminalOutcome::Released,
        },
    );
    let observed_work = WorthQueryObservedGraphReadWork {
        examined_candidates: 1,
        projected_records: 1,
        projected_fields: deferred.projected_field_count,
        relation_records_examined: 0,
        ordering_comparisons: 0,
    };
    let read_completion = entry.plan.template_completion.for_standing_point_read(
        basis_identity.clone(),
        basis_release,
        observed_work,
    );
    let mut reads = WorthQueryInvariantProjectionWork::default();
    reads.record_endpoint();
    reads.record_fields(deferred.projected_field_count);
    let receipt = WorthQueryApplicationQueryAccessReceipt::new(
        WorthQueryApplicationQueryAccessReceiptParts {
            query_identity: entry.plan.query_identity.clone(),
            parameter_binding_identity,
            graph_authority_identity: entry.plan.graph_authority_identity.to_string(),
            provider_identity: entry.plan.provider_identity.to_string(),
            basis_identity,
            basis_version: deferred.basis_version,
            basis_posture: WorthQueryApplicationQueryBasisPosture::SelectedProduct,
            lane: WorthQueryApplicationQueryLane::OneShot,
            consistency: WorthQueryApplicationQueryConsistency::SelectedProductSnapshot,
            freshness: WorthQueryApplicationQueryFreshness::SelectedAtAdmission,
            predicate_index_generation: None,
            target_identity_index_generation: None,
            ordered_index_generation: None,
            read_completion,
            canonical_work: entry.plan.canonical_work,
            authorization_work: WorthQueryApplicationAuthorizationWorkEvidence::default(),
            examined_candidate_count: 1,
            predicate_work_units: 1,
            projected_record_count: 1,
            projected_field_count: deferred.projected_field_count,
            reads,
            root_path_steps: None,
            ordering_comparison_count: 0,
            ordered_index_entry_count: 0,
            per_result_neighbor_lookup_count: 0,
            fallback_count: 0,
            result_count: 1,
            truncation_count: 0,
            total_work_units: 1,
            basis_released: true,
            disclosure: entry.plan.disclosure_receipt.clone(),
        },
    );
    let request_affinity = WorthQueryApplicationQueryRequestAffinity::from_standing(
        entry.facts.external_identity.clone(),
        entry.facts.adapter_identity.clone(),
        entry.facts.schema_binding.clone(),
        entry.facts.attributes.to_vec(),
        deferred.valid_until,
        deferred.request_scope.clone(),
    );
    MaterializedStandingDisclosure {
        observed_sources,
        result_set_observation,
        request_affinity,
        receipt,
        observation,
    }
}
