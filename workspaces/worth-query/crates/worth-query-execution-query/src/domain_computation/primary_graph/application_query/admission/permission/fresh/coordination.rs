use super::super::PreparedApplicationQueryPermission;
use super::*;
use crate::domain_computation::primary_graph::application_runtime::WorthQueryPrimaryGraphApplicationRuntime;

impl<Schema: ApplicationSchema> WorthQueryPrimaryGraphApplicationRuntime<Schema> {
    /// Resolve the installed principal and original descriptive scope on this
    /// selected root, prepare the retained source, and consume permission in
    /// one scoped callback. Neither access identity can be supplied separately.
    #[allow(clippy::too_many_arguments)]
    pub fn with_fresh_retained_query_permission<'a, Binding, R, E>(
        &'a self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        installed: &'a WorthQueryInstalledApplicationQueryBinding<Schema, Binding>,
        validated_principal: Option<
            &worth_query_installation::facade::WorthQueryValidatedPrincipalBinding,
        >,
        external: &WorthQueryAuthenticatedExternalPrincipal<Schema>,
        observed: &WorthQueryObservedSource<Binding::Query>,
        selected: &WorthQuerySelectedProductOperation<'_, Schema>,
        controls: WorthQueryApplicationQueryControls<'a, Schema>,
        inspect: impl for<'prepared> FnOnce(
            PreparedApplicationQueryPermission<
                'prepared,
                Schema,
                Binding::Query,
                Parameters<Schema, Binding>,
                ResultValue<Schema, Binding>,
                Binding::Principal,
                Binding::PrincipalIdentity,
                Scope<Schema, Binding>,
            >,
        ) -> Result<R, E>,
    ) -> Result<R, FreshQueryPermissionStop<E>>
    where
        Binding: ApplicationQueryBinding<Schema>,
    {
        let request = controls.request_scope();
        self.with_fresh_retained_query_access(
            execution,
            installed,
            validated_principal,
            external,
            observed,
            selected,
            controls,
            |access, source, principal, scope| {
                let permission = self
                    .prepare_application_query_permission(
                        execution,
                        installed.query(),
                        access,
                        source,
                        selected,
                        request,
                        principal,
                        scope,
                    )
                    .map_err(FreshQueryPermissionStop::Query)?;
                inspect(permission).map_err(FreshQueryPermissionStop::Inspect)
            },
        )
    }
}
