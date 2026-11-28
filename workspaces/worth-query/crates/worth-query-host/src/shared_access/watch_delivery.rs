//! Capped wire encoding of fresh shared-watch rows.

use worth_query_admission::facade::authenticated_principal::{
    WorthQueryAuthenticatedExternalPrincipal, WorthQueryRequestScope,
};
use worth_query_declaration::facade::{
    application_query::{
        ApplicationLiveQueryIntent, ApplicationQueryBinding, ApplicationQueryIntent,
        ApplicationQueryScopeBinding, ApplicationQueryScopeResolution,
    },
    application_schema::{
        ApplicationOperationMarkerIdentity, ApplicationSchema, ApplicationStructuredValueBinding,
    },
};
use worth_query_execution::facade::{
    application_contribution::WorthQueryAdvancementPhase,
    primary_graph::{
        WorthQueryApplicationLiveLease, WorthQueryApplicationLiveOutcome,
        WorthQueryApplicationProjection, WorthQueryAuthenticatedPrincipal,
        WorthQueryPrimaryGraphApplicationRuntime,
    },
};
use worth_query_publication::facade::application_entry::WorthQueryApplicationRequestExt;

use super::binding::WorthQuerySharedAccessProgram;
use super::capped_writer::{write_encoded_rows, RemoteByteWriter};
use super::denial::{
    AuthorizationRefusalReason, BudgetRefusalReason, SharedAccessDenial, WatchRefusalReason,
};
use super::scope_binding::clamped_query_row_limit;
use super::server_dispatch::map_query_denial;
use super::types::RemoteServerLimits;

pub(super) type IntentBinding<S, P> =
    <<P as WorthQuerySharedAccessProgram<S>>::QueryIntent as ApplicationQueryIntent<S>>::Binding;
pub(super) type QueryMarker<S, P> = <IntentBinding<S, P> as ApplicationQueryBinding<S>>::Query;
pub(super) type QueryParams<S, P> = <<IntentBinding<S, P> as ApplicationQueryBinding<S>>::ParameterBinding as ApplicationStructuredValueBinding>::Value;
pub(super) type QueryResult<S, P> = <<IntentBinding<S, P> as ApplicationQueryBinding<S>>::ResultBinding as ApplicationStructuredValueBinding>::Value;
pub(super) type QueryPrincipal<S, P> =
    <IntentBinding<S, P> as ApplicationQueryBinding<S>>::Principal;
pub(super) type QueryPrincipalId<S, P> =
    <IntentBinding<S, P> as ApplicationQueryBinding<S>>::PrincipalIdentity;
pub(super) type QueryScope<S, P> = <<IntentBinding<S, P> as ApplicationQueryBinding<S>>::ScopeBinding as ApplicationQueryScopeBinding<S>>::Scope;
pub(super) type QueryTarget<S, P> =
    <<P as WorthQuerySharedAccessProgram<S>>::QueryIntent as ApplicationLiveQueryIntent<S>>::Target;
pub(super) type QueryLiveCause<S, P> =
    <<P as WorthQuerySharedAccessProgram<S>>::QueryIntent as ApplicationLiveQueryIntent<S>>::LiveCause;

pub(super) type LiveLease<'home, S, P> = WorthQueryApplicationLiveLease<
    'home,
    S,
    QueryMarker<S, P>,
    QueryParams<S, P>,
    QueryResult<S, P>,
    QueryPrincipal<S, P>,
    QueryPrincipalId<S, P>,
    QueryScope<S, P>,
    QueryTarget<S, P>,
    QueryLiveCause<S, P>,
>;

/// Executes the initial governed read and streams its rows directly into `writer`.
pub(super) fn write_initial_watch_rows<Schema, Program>(
    app: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
    caller: (
        &WorthQueryAuthenticatedExternalPrincipal<Schema>,
        &WorthQueryRequestScope,
    ),
    args: (&Program::ScopeId, Program::QueryIntent, RemoteServerLimits),
    writer: &mut RemoteByteWriter,
) -> Result<(), SharedAccessDenial>
where
    Schema: ApplicationSchema + 'static,
    Program: WorthQuerySharedAccessProgram<Schema>,
    <IntentBinding<Schema, Program> as ApplicationQueryBinding<Schema>>::ScopeBinding:
        ApplicationQueryScopeResolution<Schema, QueryPrincipalId<Schema, Program>>,
    QueryResult<Schema, Program>:
        WorthQueryApplicationProjection<Schema, QueryMarker<Schema, Program>> + Clone,
    <Program::ReadOperation as ApplicationOperationMarkerIdentity<Schema>>::InputBinding:
        ApplicationStructuredValueBinding<Value = Program::ReadCapabilityInput>,
{
    let (external, request_scope) = caller;
    let (scope_id, intent, limits) = args;
    let max_rows = clamped_query_row_limit::<Schema, Program>(app, limits)?;
    let result = app
        .request(external, request_scope)
        .query(intent)
        .limit_results(max_rows)
        .execute_governed(
            Program::read_capability(),
            Program::read_operation(),
            Program::build_read_capability_input(scope_id),
        )
        .map_err(map_query_denial)?;
    let rows = result.rows();
    write_encoded_rows(
        writer,
        rows.len(),
        rows.iter().cloned().map(Program::project_row),
    )
}

/// Encodes the latest authorized Bridge delivery into a pre-capped writer.
pub(super) fn write_watch_update<Schema, Program>(
    lease: &mut LiveLease<'_, Schema, Program>,
    phase: &WorthQueryAdvancementPhase<'_>,
    principal: &WorthQueryAuthenticatedPrincipal<
        Schema,
        QueryPrincipal<Schema, Program>,
        QueryPrincipalId<Schema, Program>,
    >,
    args: (&WorthQueryRequestScope, u32),
) -> Result<Vec<u8>, SharedAccessDenial>
where
    Schema: ApplicationSchema + 'static,
    Program: WorthQuerySharedAccessProgram<Schema>,
    QueryResult<Schema, Program>:
        WorthQueryApplicationProjection<Schema, QueryMarker<Schema, Program>> + Clone,
{
    let (request_scope, max_frame_bytes) = args;
    let mut writer = RemoteByteWriter::new(max_frame_bytes);
    match lease.next(phase, principal, request_scope) {
        WorthQueryApplicationLiveOutcome::Delivered(update) => {
            writer.write_u8(1)?;
            write_encoded_rows(
                &mut writer,
                1,
                std::iter::once(Program::project_row(update.result().clone())),
            )?;
        }
        WorthQueryApplicationLiveOutcome::Pending => writer.write_u8(0)?,
        other => return Err(map_terminal_live_outcome(other)),
    }
    Ok(writer.into_bytes())
}

fn map_terminal_live_outcome<Q, R>(
    outcome: WorthQueryApplicationLiveOutcome<Q, R>,
) -> SharedAccessDenial {
    match outcome {
        WorthQueryApplicationLiveOutcome::AuthorizationDenied(_) => {
            SharedAccessDenial::AuthorizationRefused(
                AuthorizationRefusalReason::WatchCapabilityRevoked,
            )
        }
        WorthQueryApplicationLiveOutcome::StalePrincipal => {
            SharedAccessDenial::AuthorizationRefused(AuthorizationRefusalReason::StalePrincipal)
        }
        WorthQueryApplicationLiveOutcome::StaleScope => {
            SharedAccessDenial::AuthorizationRefused(AuthorizationRefusalReason::StaleScope)
        }
        WorthQueryApplicationLiveOutcome::Overflow(_) => {
            SharedAccessDenial::WatchRefused(WatchRefusalReason::WatchOverflow)
        }
        WorthQueryApplicationLiveOutcome::Closed => {
            SharedAccessDenial::WatchRefused(WatchRefusalReason::WatchClosed)
        }
        WorthQueryApplicationLiveOutcome::ExecutionRequest(_)
        | WorthQueryApplicationLiveOutcome::Cancelled
        | WorthQueryApplicationLiveOutcome::DeadlineExceeded => {
            SharedAccessDenial::BudgetRefused(BudgetRefusalReason::ExecutionResourceDenied)
        }
        WorthQueryApplicationLiveOutcome::ProjectionDenied(_)
        | WorthQueryApplicationLiveOutcome::CauseDenied(_)
        | WorthQueryApplicationLiveOutcome::Unavailable
        | WorthQueryApplicationLiveOutcome::Delivered(_)
        | WorthQueryApplicationLiveOutcome::Pending => SharedAccessDenial::HostUnavailable,
    }
}
