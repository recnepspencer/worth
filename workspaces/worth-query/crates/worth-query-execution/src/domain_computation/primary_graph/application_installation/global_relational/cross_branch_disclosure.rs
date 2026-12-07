//! Cross-branch results are disclosed only to a principal holding the
//! projection's declared ability on the global record the key names.
//!
//! Every refusal is decided from the principal, the global revision and the
//! declaration alone, before the projection is read, so it is identical
//! whether or not any branch references the key.
use super::{GlobalQueryApplication, GlobalQueryDenial};
use worth_execution::ExecutionRequest;
use worth_query_admission::facade::authenticated_principal::WorthQueryAuthenticatedExternalPrincipal;
use worth_query_declaration::facade::{
    application_schema::ApplicationSchema,
    authentication::WorthQueryExternalPrincipalIdentity,
    cross_branch_projection::{CrossBranchProjectionDeclaration, WorthCrossBranchProjectionSpec},
};
use worth_query_execution_query::facade::primary_graph::cross_branch::{
    CrossBranchKeyResult, CrossBranchProjectionReads,
};

type Spec<R> = <R as CrossBranchProjectionReads>::Projection;
type Key<R> = <Spec<R> as WorthCrossBranchProjectionSpec>::Key;
type Output<R> = <Spec<R> as WorthCrossBranchProjectionSpec>::Output;

impl<S: ApplicationSchema> GlobalQueryApplication<S> {
    /// Reads `key`'s Home-wide result for `principal` and the forkers it acts
    /// for, refused with `CrossBranchDisclosureDenied` unless each holds the
    /// projection's ability on the record whose key field holds `key`.
    pub fn disclose_cross_branch<R>(
        &self,
        request: &ExecutionRequest<'_, '_>,
        principal: &WorthQueryAuthenticatedExternalPrincipal<S>,
        forkers: &[WorthQueryExternalPrincipalIdentity],
        projection: &R,
        key: &Key<R>,
    ) -> Result<CrossBranchKeyResult<Output<R>>, GlobalQueryDenial>
    where
        R: CrossBranchProjectionReads,
        Spec<R>: CrossBranchProjectionDeclaration<Schema = S>,
        Output<R>: Send,
    {
        self.authorize_disclosure(request, principal, forkers, projection, key)
            .map_err(|_| GlobalQueryDenial::CrossBranchDisclosureDenied)?;
        projection
            .read_key(key)
            .map_err(|_| GlobalQueryDenial::CrossBranchUnavailable)
    }

    fn authorize_disclosure<R>(
        &self,
        request: &ExecutionRequest<'_, '_>,
        principal: &WorthQueryAuthenticatedExternalPrincipal<S>,
        forkers: &[WorthQueryExternalPrincipalIdentity],
        projection: &R,
        key: &Key<R>,
    ) -> Result<(), GlobalQueryDenial>
    where
        R: CrossBranchProjectionReads,
        Spec<R>: CrossBranchProjectionDeclaration<Schema = S>,
    {
        use GlobalQueryDenial as Denial;
        let ability = <Spec<R> as CrossBranchProjectionDeclaration>::ABILITY;
        // Another Home's projection never answers this Home's principals.
        if !projection.installed_on(&self.world) {
            return Err(Denial::AuthorizationDenied);
        }
        let (names, value) = projection
            .key_record(key)
            .ok_or(Denial::AuthorizationDenied)?;
        if principal.is_expired() || names.0 != ability.scope() {
            return Err(Denial::AuthorizationDenied);
        }
        let requirement = self
            .installation
            .schema
            .installed_ability_requirement(ability.ability(), ability.scope())
            .ok_or(Denial::AuthorizationDenied)?;
        let policy = self
            .installation
            .authorization
            .policy(requirement)
            .map_err(Box::new)
            .map_err(Denial::AuthorizationPolicy)?;
        let layout = self
            .installation
            .layout
            .principal_bindings()
            .map(|(_, layout)| layout)
            .find(|layout| layout.principal_kind == policy.principal_kind())
            .ok_or(Denial::AuthorizationDenied)?;
        let selected = self.world.snapshot().map_err(Denial::from)?;
        let resolved = self.resolve_principal(request, &selected, layout, principal.identity())?;
        let found = self.lookup_scope_value(request, &selected, names, &value)?;
        let subjects = self.subjects(
            request,
            &selected,
            layout,
            resolved.entity,
            principal,
            forkers,
        )?;
        self.require_allowed(request, &selected, layout, &subjects, &found, requirement)
    }
}
