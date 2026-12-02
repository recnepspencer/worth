//! Open a managed live index watch with the session's delivery settings.
use super::{
    ApplicationManagedIndexQueryIntent, ApplicationQueryBinding, ApplicationQueryScopeResolution,
    ApplicationSchema, QueryBinding, QueryMarker, QueryRow, WorthQueryApplicationProjection,
    WorthQueryApplicationRequestQueryDenial, WorthQueryTypedManagedIndexWatch,
};
use crate::session::SessionLive;

impl<'home, Schema: ApplicationSchema, Program> SessionLive<'_, 'home, Schema, Program> {
    /// Opens an inverse-routed live watch over a managed-index query declared
    /// with `#[worth_query(..., managed_index = Idx, lanes = OneShotAndLive)]`.
    pub fn watch<Intent>(
        &self,
        intent: Intent,
    ) -> Result<
        WorthQueryTypedManagedIndexWatch<Schema, Intent>,
        WorthQueryApplicationRequestQueryDenial,
    >
    where
        Intent: ApplicationManagedIndexQueryIntent<Schema> + Clone,
        <QueryBinding<Schema, Intent> as ApplicationQueryBinding<Schema>>::ScopeBinding:
            ApplicationQueryScopeResolution<
                Schema,
                <QueryBinding<Schema, Intent> as ApplicationQueryBinding<Schema>>::PrincipalIdentity,
            >,
        QueryRow<Schema, Intent>: WorthQueryApplicationProjection<Schema, QueryMarker<Schema, Intent>>,
{
        let scope = self.session.fresh_scope();
        let principal = self.session.call_principal();
        let request = self.session.request_as(&principal, &scope);
        let query_req = self.session.limit_query(request.query(intent.clone()));
        let (initial, watch) = self
            .session
            .with_funded_advancement(&scope, |phase| {
                query_req.watch_index_with_delivery_in_advancement::<Intent::Index>(
                    &phase,
                    self.session.settings.live_delivery,
                    self.session.settings.live_wake.clone(),
                )
            })
            .map_err(WorthQueryApplicationRequestQueryDenial::ExecutionRequest)??;
        Ok(WorthQueryTypedManagedIndexWatch {
            intent,
            watch,
            result_limit: self.session.settings.query_result_limit,
            current: Some(initial.into_rows()),
            withheld: None,
            last_notification: None,
        })
    }
}
