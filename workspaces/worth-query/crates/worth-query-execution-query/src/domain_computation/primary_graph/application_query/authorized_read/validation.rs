//! The same actual current READ/security checks before callbacks and payload reads.
use super::*;

pub fn validate_current_read_at_basis<S: ApplicationSchema, Q, P, R, A, I, C>(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    application: &WorthQueryPrimaryGraphApplicationRuntime<S>,
    entity_resolution: &WorthQueryInstalledEntityResolutionContext,
    runtime: &worth_relational::facade::runtime::RelationalRuntime,
    current: &worth_relational::facade::snapshots::SnapshotHandle,
    plan: &WorthQueryAdmittedApplicationQueryPlan<'_, S, Q, P, R, A, I, C>,
) -> Result<WorthQueryApplicationAuthorizationWorkEvidence, WorthQueryAuthorizedApplicationReadDenial>
{
    if exact_public_access(plan, current) {
        return Ok(plan
            .authorization_work
            .with_execution_security_product_resolution());
    }
    let authorization_work = validate_current_authorization(
        execution,
        application,
        entity_resolution,
        runtime,
        current,
        plan,
    )?
    .with_execution_security_product_resolution();
    if let Some(metadata) = &plan.history_metadata {
        metadata
            .validate(execution, application, runtime, current, plan)
            .map_err(WorthQueryAuthorizedApplicationReadDenial::from)?;
    }
    entity_resolution
        .at_snapshot(
            runtime,
            plan.basis.snapshot_handle(),
            WorthQueryPrincipalResolutionMode::Ordinary,
        )
        .and_then(|truth| truth.validate_entity_freshness(execution, plan.scope))
        .map_err(|denial| {
            freshness_denial(
                denial,
                super::super::WorthQueryScopeFreshnessCheck::SelectedTruth,
                plan.basis.snapshot_handle(),
            )
        })?;
    Ok(authorization_work)
}

/// A fresh World security admission supplied the same registered, immutable
/// snapshot on which the plan already validated principal and scope. A pinned
/// historical read with independent current security cannot use this proof.
fn exact_public_access<S, Q, P, R, A, I, C>(
    plan: &WorthQueryAdmittedApplicationQueryPlan<'_, S, Q, P, R, A, I, C>,
    current: &worth_relational::facade::snapshots::SnapshotHandle,
) -> bool {
    use crate::domain_computation::authorization::WorthQueryRetainedAuthorizationDecisionFacts;
    let WorthQueryAdmittedApplicationQueryPlan {
        planned_batch_item: _,
        retain_expression_context: _,
        retain_projection_for_inspection: _,
        root_window: _,
        runtime_authority: _,
        graph_authority_identity: _,
        provider_identity: _,
        query: _,
        principal,
        scope: _,
        scope_read: _,
        parameters: _,
        controls,
        canonical_work: _,
        continuation_index_id: _,
        continuation_state: _,
        basis,
        index_posture: _,
        security_product: _,
        graph_work: _,
        authorization,
        authorization_work: _,
        exact_access_snapshot,
        selected_access: _,
        governance,
        history_metadata,
    } = plan;

    let principal_only = match authorization {
        WorthQueryRetainedAuthorizationDecisionFacts::Principal(_) => true,
        WorthQueryRetainedAuthorizationDecisionFacts::Abilities {
            principal: _,
            decisions: _,
        }
        | WorthQueryRetainedAuthorizationDecisionFacts::Capability(_) => false,
    };
    principal_only
        && governance.permits_principal_only_snapshot_reuse()
        && history_metadata.is_none()
        && controls.lane() == worth_query_admission::facade::application_query::WorthQueryApplicationQueryLane::OneShot
        && controls.request_scope().interruption().is_none()
        && !principal.is_expired()
        && *exact_access_snapshot == Some(current.snapshot_id())
        && current == basis.snapshot_handle()
}

/// No payload or Query completion proof is manufactured by this preflight.
/// All Native/security borrows end before the pure provider can run.
pub(in crate::domain_computation::primary_graph::application_query) fn admit_before_callback<
    S: ApplicationSchema,
    Q,
    P,
    R,
    A,
    I,
    C,
>(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    application: &WorthQueryPrimaryGraphApplicationRuntime<S>,
    plan: &WorthQueryAdmittedApplicationQueryPlan<'_, S, Q, P, R, A, I, C>,
) -> Result<
    Option<super::super::row_audience::RowAudience>,
    WorthQueryAuthorizedApplicationReadDenial,
> {
    let security = admit_read_security(execution, application, &plan.security_product, &plan.basis, &plan.index_posture)
        .map_err(|cause| WorthQueryAuthorizedApplicationReadDenial::Authorization(
            worth_query_execution_runtime::facade::WorthQueryOperationAuthorizationDenial::new(
                worth_query_execution_contracts::facade::WorthQueryOperationAuthorizationDenialKind::from(cause), plan.query.name(),
            )
        ))?;
    let graph = application
        .primary_graph()
        .ok_or(WorthQueryAuthorizedApplicationReadDenial::Session)?;
    let entity_resolution = graph.retain_entity_resolution_context();
    super::super::ApplicationQueryNativeAccess::acquire().with_runtime(
        graph,
        execution,
        || WorthQueryAuthorizedApplicationReadDenial::Session,
        |runtime| {
            validate_current_read_at_basis(
                execution,
                application,
                &entity_resolution,
                runtime,
                security.snapshot_handle(),
                plan,
            )?;
            application
                .admit_row_audience(execution, runtime, security.snapshot_handle(), plan)
                .map_err(WorthQueryAuthorizedApplicationReadDenial::Authorization)
        },
    )
}
