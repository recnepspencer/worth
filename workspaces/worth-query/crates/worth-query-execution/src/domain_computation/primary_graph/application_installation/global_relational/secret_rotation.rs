use worth_foundational::facade::{AspectValue, KeyVersion, KmsScopeName, SecretCustodyDenial};
use worth_query_admission::facade::authenticated_principal::{
    WorthQueryAuthenticatedExternalPrincipal, WorthQueryRequestScope,
};
use worth_query_declaration::facade::application_schema::{
    fragment::{Fragment, Global, RecordSelection},
    ApplicationAbilityRef, ApplicationBindingContext, ApplicationScalarValueBinding,
    ApplicationSchema,
};
use worth_query_execution_runtime::facade::request_execution::WorthQueryAdvancementPhase;
use worth_runtime_bridge::facade::BridgeLivePublicationWakes;

use super::{GlobalQueryApplication, GlobalQueryDenial};
mod branch;
use crate::facade::{
    primary_graph::WorthQueryPrimaryGraphApplicationRuntime, product::WorthQueryProductBranch,
};

/// Installation contract for the global record whose key names a KMS scope.
/// Its installed `RotateSecrets` policy is evaluated for every rotation.
pub struct SecretRotationAuthorization<S> {
    principal_binding: &'static str,
    scope: (&'static str, &'static str, &'static str),
    encode: fn(&str) -> Option<AspectValue>,
    schema: std::marker::PhantomData<fn() -> S>,
}

impl<S: ApplicationSchema> SecretRotationAuthorization<S> {
    pub fn global<C, A, F>(
        _context: C,
        ability: ApplicationAbilityRef<S, A, F::Entity>,
        scope_key: F,
    ) -> Option<Self>
    where
        C: ApplicationBindingContext<S>,
        F: RecordSelection<Value = String>,
        F::Fragment: Fragment<Truth = Global>,
    {
        (ability.name() == "RotateSecrets" && ability.scope() == scope_key.entity()).then(|| Self {
            principal_binding: C::principal_binding().name(),
            scope: (scope_key.entity(), scope_key.aspect(), scope_key.field()),
            encode: |value| F::Binding::encode(&value.to_owned()).ok(),
            schema: std::marker::PhantomData,
        })
    }
}

#[derive(Debug)]
pub enum SecretRotationDenial {
    AccessDenied,
    RotationAuthorizationMissing,
    Authorization(GlobalQueryDenial),
    Execution(worth_query_execution_contracts::facade::WorthQueryAdvancementDenial),
    Custody(SecretCustodyDenial),
    TargetVersionInactive,
    ReadUnavailable,
    WorkLimit,
    CommitRejected,
    Publication(crate::domain_computation::primary_graph::product_operation::branch_merge::WorthQueryBranchMergeDenial),
}

#[derive(Debug)]
pub struct SecretRotationReport {
    pub rotated_fields: usize,
    pub revision: Option<u64>,
}

impl<S: ApplicationSchema> GlobalQueryApplication<S> {
    /// Establish the global policy decision before accessing any secret envelope.
    pub fn rotate_branch_secrets(
        &self,
        application: &WorthQueryPrimaryGraphApplicationRuntime<S>,
        phase: &WorthQueryAdvancementPhase<'_>,
        branch: WorthQueryProductBranch,
        request: &WorthQueryRequestScope,
        principal: &WorthQueryAuthenticatedExternalPrincipal<S>,
        authorization: &SecretRotationAuthorization<S>,
        (scope, version): (&KmsScopeName, KeyVersion),
    ) -> Result<(SecretRotationReport, BridgeLivePublicationWakes), SecretRotationDenial> {
        use SecretRotationDenial as Denial;
        if !application.inner.uses_global_principal_source(&self.world)
            || principal.binding_identity() != &application.installed_schema().binding_identity()
            || principal.confinement().is_some()
            || !application
                .runtime_clock()
                .admission_clock()
                .same_clock(principal.clock())
        {
            return Err(Denial::AccessDenied);
        }
        let execution = phase
            .checked_execution_request_for(application.product_runtime())
            .map_err(Denial::Execution)?;
        self.require_secret_rotation(&execution, principal, authorization, scope)
            .map_err(Denial::Authorization)?;
        branch::rotate(application, execution, branch, request, scope, version)
    }

    fn require_secret_rotation(
        &self,
        request: &worth_execution::ExecutionRequest<'_, '_>,
        principal: &WorthQueryAuthenticatedExternalPrincipal<S>,
        authorization: &SecretRotationAuthorization<S>,
        scope: &KmsScopeName,
    ) -> Result<(), GlobalQueryDenial> {
        use GlobalQueryDenial as Denial;
        let layout = self
            .installation
            .layout
            .principal_binding(authorization.principal_binding)
            .ok_or(Denial::AuthorizationDenied)?;
        let requirement = self
            .installation
            .schema
            .installed_ability_requirement("RotateSecrets", authorization.scope.0)
            .ok_or(Denial::AuthorizationDenied)?;
        let source = self.world.snapshot().map_err(Denial::from)?;
        let actor = self.resolve_principal(request, &source, layout, principal.identity())?;
        let value = (authorization.encode)(scope.as_str()).ok_or(Denial::InvalidScope)?;
        let scope = self.lookup_scope_value(request, &source, authorization.scope, &value)?;
        self.require_allowed(
            request,
            &source,
            layout,
            &[actor.entity],
            &scope,
            requirement,
        )?;
        if principal.is_expired() {
            return Err(Denial::AuthorizationDenied);
        }
        Ok(())
    }
}
