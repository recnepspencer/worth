use super::expression_context::retain_expression_context;
use super::{
    admit_request, denial, validate_authentication_lifetime, validate_basis_lifetime,
    WorthQueryApplicationOneShotDenial, WorthQueryApplicationOneShotDenialKind,
    WorthQueryApplicationOneShotResult,
};
use crate::domain_computation::primary_graph::application_query::{
    access_receipt::{
        WorthQueryApplicationQueryReceiptBasis, WorthQueryApplicationQueryReceiptIdentity,
    },
    read_execution::{project_non_live_kernel_with_decode, RawNonLiveKernelOutcome},
    WorthQueryAdmittedApplicationQueryPlan, WorthQueryApplicationAuthorizationWorkEvidence,
    WorthQueryApplicationProjection, WorthQueryApplicationQueryAccessReceipt,
};
use crate::domain_computation::primary_graph::value_decode::ValueDecodeState;
use crate::domain_computation::primary_graph::WorthQueryPrimaryGraphApplicationRuntime;
use std::marker::PhantomData;
use worth_query_declaration::facade::application_schema::ApplicationSchema;
use worth_query_execution_attempt::facade::ports::ObservedResultSetInternalPort as _;
use worth_query_execution_lineage::facade::ports::{
    ObservedSourceInternalPort as _, ObservedSourceParts,
};
use worth_query_execution_runtime::facade::ports::ProductObservationLeaseInternalPort as _;
mod ordinary;
pub use ordinary::{
    complete_one_shot, complete_one_shot_with_projection, finalize_one_shot,
    finalize_one_shot_with_decode,
};
mod completed;
pub mod material;
pub use completed::CompletedOneShotRead;
mod decode_denial;
mod result_set_footprint;
mod source_meanings;
pub mod source_storage;
pub use decode_denial::value_decode_denial;
use result_set_footprint::ResultSetFootprint;
pub fn complete_one_shot_with_capture<
    Schema,
    Query,
    Parameters,
    QueryResult,
    Principal,
    PrincipalIdentity,
    Scope,
    Projected,
    Capture,
    E,
>(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    application: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
    decode: &ValueDecodeState,
    plan: WorthQueryAdmittedApplicationQueryPlan<
        '_,
        Schema,
        Query,
        Parameters,
        QueryResult,
        Principal,
        PrincipalIdentity,
        Scope,
    >,
    mut kernel: RawNonLiveKernelOutcome,
    authorization_work: WorthQueryApplicationAuthorizationWorkEvidence,
    read_proof: crate::domain_computation::provider_session::WorthQuerySessionGraphReadProof,
    project: impl FnOnce(
        RawNonLiveKernelOutcome,
        &super::super::disclosure::WorthQueryApplicationQueryGovernance,
        &worth_query_admission::facade::authenticated_principal::WorthQueryRequestScope,
        &str,
    ) -> Result<
        super::super::read_execution::ProjectedNonLiveKernelOutcome<Projected>,
        WorthQueryApplicationOneShotDenial,
    >,
    capture: impl FnOnce(
        &super::super::projection::WorthQueryApplicationDisclosedProjectionTree,
        &WorthQueryAdmittedApplicationQueryPlan<
            '_,
            Schema,
            Query,
            Parameters,
            QueryResult,
            Principal,
            PrincipalIdentity,
            Scope,
        >,
    ) -> Result<Capture, E>,
) -> Result<CompletedOneShotRead<Query, Projected, Capture>, E>
where
    Schema: ApplicationSchema,
    E: From<WorthQueryApplicationOneShotDenial>,
{
    if let Some(cause) = decode.denial() {
        return Err(value_decode_denial(cause, plan.query.name()).into());
    }
    // Only the private managed-source kernel supplies this original grant.
    let allocation = kernel
        .raw
        .material_source
        .as_ref()
        .map(std::sync::Arc::clone);
    let material = allocation
        .as_ref()
        .map(|allocation| material::MaterialCompletion::new(execution, allocation));
    let material_failure = |cause| source_meanings::denied(cause, plan.query.name());
    if let Some(material) = &material {
        if plan.retain_expression_context {
            return Err(denial(
                WorthQueryApplicationOneShotDenialKind::ExpressionContextUnavailable,
                plan.query.name(),
                plan.query.name(),
            )
            .into());
        }
        material
            .affinity(plan.principal)
            .map_err(material_failure)?;
    }
    let request_affinity =
        super::super::admitted_result::WorthQueryApplicationQueryRequestAffinity::new(
            plan.principal,
            plan.controls.request_scope(),
        );
    let expression_context = if plan.retain_expression_context {
        Some(std::sync::Arc::new(
            retain_expression_context(
                plan.query.read_graph(),
                plan.query.expression_context_schema(),
                &kernel.raw,
                plan.controls.request_scope(),
            )
            .map_err(|kind| denial(kind, plan.query.name(), plan.query.name()))?,
        ))
    } else {
        None
    };
    let (source_footprints, result_set_selection) = ResultSetFootprint::take_rows(&mut kernel)
        .map_err(|kind| denial(kind, plan.query.name(), plan.query.name()))?;
    let set_footprint = ResultSetFootprint::prepare(
        plan.scope.entity_id(),
        result_set_selection,
        expression_context.is_some(),
        &source_footprints,
    )
    .map_err(|kind| denial(kind, plan.query.name(), plan.query.name()))?;
    let request = plan.controls.request_scope();
    if let Some(material) = &material {
        material
            .basis(plan.basis.identity())
            .map_err(material_failure)?;
    }
    let basis_identity = plan.basis.identity().clone();
    let basis_version = plan.basis.version_id();
    let parameter_binding_identity = *plan.parameters.identity();
    admit_request(request, plan.query.name())?;
    let capture = capture(&kernel.raw.rows, &plan)?;
    let retained_projection = if plan.retain_projection_for_inspection {
        Some(super::super::projection::retained_projection::retain(
            execution,
            &mut kernel.raw,
            plan.query.read_graph(),
            &plan.governance,
            plan.query.binding_observation().is_some(),
            plan.query.name(),
        )?)
    } else {
        None
    };
    let scope_selector = if material.is_some() {
        material::retain_scope(execution, plan.scope, plan.query.name())?
    } else {
        plan.scope.retain_scope_selector()
    };
    if let Some(material) = &material {
        material
            .original_metadata(plan.query.name())
            .map_err(material_failure)?;
    }
    // The installed Query's one shared name: observed sources clone the Arc.
    let query_identifier = std::sync::Arc::clone(plan.query.shared_name());
    let result_set_footprint = set_footprint.materialize();
    let invocation_managed_source = result_set_footprint.maintained_source().cloned();
    let invocation_source_authorization = result_set_footprint.source_authorization().cloned();
    let branch = std::sync::Arc::clone(basis_identity.descriptor().shared_branch_id());
    let mut source_comparisons = crate::domain_computation::primary_graph::source_read_equivalence::SourceReadEquivalence::default();
    let meanings = source_meanings::SourceMeanings {
        execution,
        registry: application.source_meanings(),
        query: plan.query.identity().as_bytes(),
        parameters: parameter_binding_identity.bytes(),
        selection: basis_identity.selection(),
        allocation: allocation.as_ref(),
        request,
        query_name: plan.query.name(),
    };
    let row_meanings = meanings.rows(source_footprints, &mut source_comparisons)?;
    let source_parameters = std::sync::Arc::new(
        super::super::observed_source::WorthQueryRetainedObservedParameters::new(
            plan.parameters,
            plan.query.binding_observation().cloned(),
            row_meanings,
            plan.controls
                .original_settled_producer_for(plan.basis.selected_product().observation()),
            retained_projection,
        ),
    );
    let mut observed_sources = if let Some(material) = &material {
        material
            .source_headers(source_parameters.row_meanings().len())
            .map_err(material_failure)?
    } else {
        Vec::with_capacity(source_parameters.row_meanings().len())
    };
    for source_meaning in source_parameters.row_meanings() {
        admit_request(request, plan.query.name())?;
        observed_sources.push(super::super::WorthQueryObservedSource::from_parts(
            ObservedSourceParts {
                expression_context: expression_context.clone(),
                runtime_authority: plan.runtime_authority.as_u64(),
                schema_binding: plan.query.binding_identity().clone(),
                query_identity: plan.query.identity().clone(),
                parameter_binding_identity,
                parameters: std::sync::Arc::clone(&source_parameters),
                query_identifier: std::sync::Arc::clone(&query_identifier),
                branch: std::sync::Arc::clone(&branch),
                selection: basis_identity.selection().clone(),
                model_root: plan.scope.entity_id(),
                source_meaning: std::sync::Arc::clone(source_meaning),
                invocation_managed_source: invocation_managed_source.clone(),
                invocation_source_authorization: invocation_source_authorization.clone(),
                scope_selector: std::sync::Arc::clone(&scope_selector),
                _marker: PhantomData,
            },
        ));
    }
    let result_set_meaning = meanings.result_set(result_set_footprint, &mut source_comparisons)?;
    let result_set_observation = super::super::WorthQueryObservedResultSet::from_source(
        super::super::WorthQueryObservedSource::from_parts(ObservedSourceParts {
            expression_context,
            runtime_authority: plan.runtime_authority.as_u64(),
            schema_binding: plan.query.binding_identity().clone(),
            query_identity: plan.query.identity().clone(),
            parameter_binding_identity,
            parameters: source_parameters,
            query_identifier,
            branch,
            selection: basis_identity.selection().clone(),
            model_root: plan.scope.entity_id(),
            source_meaning: result_set_meaning,
            invocation_managed_source,
            invocation_source_authorization,
            scope_selector,
            _marker: PhantomData,
        }),
    );
    let basis_release = plan.basis.release();
    // A producer's exact selected wave may retain the authentic native
    // resources. The receipt separately reports physical release; completing
    // this read requires surrendering its own complete local custody.
    let released = basis_release.custody_released();
    if !released {
        return Err(denial(
            WorthQueryApplicationOneShotDenialKind::BasisReleaseFailed,
            plan.query.name(),
            plan.query.name(),
        )
        .into());
    }
    validate_basis_lifetime(&plan.controls, plan.query.name())?;
    admit_request(request, plan.query.name())?;
    validate_authentication_lifetime(application, plan.principal, plan.query.name())?;

    let projected = project(kernel, &plan.governance, request, plan.query.name());
    decode
        .check(execution)
        .map_err(|cause| value_decode_denial(cause, plan.query.name()))?;
    admit_request(request, plan.query.name())?;
    validate_authentication_lifetime(application, plan.principal, plan.query.name())?;
    let (rows, mut kernel_receipt) = projected?.into_parts();
    if rows.len() < observed_sources.len() {
        observed_sources.truncate(rows.len());
    }
    let window_progress = kernel_receipt.read.window_progress.take();
    let row_projected_bytes = std::mem::take(&mut kernel_receipt.read.row_projected_bytes);
    let (read_completion, source_context) = completed::complete_query(
        plan.graph_work,
        read_proof,
        kernel_receipt.observed_graph_read_work(),
        basis_release,
        allocation.is_some(),
        plan.query.name(),
    )?;
    let receipt = WorthQueryApplicationQueryAccessReceipt::from_non_live_kernel(
        WorthQueryApplicationQueryReceiptIdentity {
            query_identity: plan.query.identity().clone(),
            parameter_binding_identity,
            graph_authority_identity: plan.graph_authority_identity,
            provider_identity: plan.provider_identity,
        },
        WorthQueryApplicationQueryReceiptBasis {
            identity: basis_identity,
            version: basis_version,
            posture: plan.controls.basis_posture(),
            lane: plan.controls.lane(),
            consistency: plan.controls.consistency(),
            freshness: plan.controls.freshness(),
            released,
        },
        read_completion,
        plan.canonical_work,
        authorization_work,
        plan.governance.receipt(),
        kernel_receipt,
    )
    .with_row_disclosure(plan.query.read_graph().requires_row_audience());
    Ok(CompletedOneShotRead {
        read: WorthQueryApplicationOneShotResult {
            rows,
            observed_sources,
            result_set_observation,
            request_affinity,
            receipt,
            window_progress,
            row_projected_bytes,
        },
        capture,
        material_source: allocation,
        source_context,
        authorization: plan.authorization,
        governance: plan.governance,
    })
}
