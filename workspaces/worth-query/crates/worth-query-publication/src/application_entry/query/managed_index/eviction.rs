//! Original-request current-cache eviction uses ordinary Parent admission.
use super::completion::completed_effect;
use super::*;
impl<'application, 'principal, 'scope, Schema, Intent>
    WorthQueryApplicationQueryRequest<'application, 'principal, 'scope, Schema, Intent>
where
    Schema: ApplicationSchema,
    Intent: ApplicationQueryIntent<Schema>,
{
    /// Evicts the selected current image without reading Source content.
    /// Historical images may retain immutable material. Maintained candidate
    /// reads reconstruct only under their installed cold policy.
    pub fn evict_index<I: ApplicationManagedIndexBinding<Schema>>(
        self,
        index: &WorthQueryManagedIndex<Schema, I>,
    ) -> Result<(), WorthQueryApplicationRequestQueryDenial>
    where
        <Intent::Binding as ApplicationQueryBinding<Schema>>::ScopeBinding:
            ApplicationQueryScopeResolution<
                Schema,
                <Intent::Binding as ApplicationQueryBinding<Schema>>::PrincipalIdentity,
            >,
    {
        let application = self.application;
        let request = self.scope;
        let mut completed = None;
        let advancement = application
            .with_application_advancement(request, |phase| {
                completed = Some(self.with_admitted_query(
                    &phase,
                    |application, binding, _, plan| {
                        application
                            .evict_application_managed_index(&phase, binding, plan, index)
                            .map_err(WorthQueryApplicationRequestQueryDenial::ManagedIndex)
                    },
                ));
            })
            .map_err(WorthQueryApplicationRequestQueryDenial::ExecutionRequest);
        completed_effect(advancement, completed)
    }
}
