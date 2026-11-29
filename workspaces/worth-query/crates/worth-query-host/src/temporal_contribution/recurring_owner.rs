//! Fresh authority and reconstruction bounds for an installed recurring rule.
use std::{marker::PhantomData, sync::Arc, time::Duration};

use worth_query_admission::facade::authenticated_principal::{
    WorthQueryAdmissionClock, WorthQueryAdmittedAuthenticationAdapter,
    WorthQueryAuthenticationAdapterAdmissionDenial, WorthQueryCancellationSource,
    WorthQueryLocalProcessPrincipal, WorthQueryRequestScope,
};
use worth_query_declaration::facade::application_schema::ApplicationSchema;
use worth_query_execution::facade::primary_graph::{
    WorthQueryTemporalPrincipalAdmission, WorthQueryTemporalPrincipalFailure,
    WorthQueryTemporalPrincipalFailureKind, WorthQueryTemporalPrincipalSource,
};
use worth_query_installation::facade::{
    WorthQueryInstalledApplicationSchema, WorthQueryTemporalIntentBounds,
};

use super::recurring::WorthQueryRecurringRuleIdentity;

/// Configuration of one installed recurring rule: the local owner whose fresh
/// authority reconstructs and fires occurrences, its admission clock and the
/// bounds of the rule's reconstructed intents.
pub struct WorthQueryRecurringConfig {
    owner: WorthQueryLocalProcessPrincipal,
    clock: WorthQueryAdmissionClock,
    bounds: Option<WorthQueryTemporalIntentBounds>,
}

/// Default reconstruction bounds: at most 64 reconstruction rows, 128 query
/// work units and 64 due wakes per observation.
const DEFAULT_RECURRING_BOUNDS: (usize, usize, usize) = (64, 128, 64);

impl WorthQueryRecurringConfig {
    pub fn new(owner: WorthQueryLocalProcessPrincipal, clock: WorthQueryAdmissionClock) -> Self {
        Self {
            owner,
            clock,
            bounds: None,
        }
    }

    /// Replaces the default reconstruction bounds.
    pub fn with_intent_bounds(mut self, bounds: WorthQueryTemporalIntentBounds) -> Self {
        self.bounds = Some(bounds);
        self
    }

    /// The configured or default reconstruction bounds.
    #[doc(hidden)]
    pub fn intent_bounds(&self) -> Result<WorthQueryTemporalIntentBounds, &'static str> {
        match self.bounds {
            Some(bounds) => Ok(bounds),
            None => {
                let (rows, work, wakes) = DEFAULT_RECURRING_BOUNDS;
                WorthQueryTemporalIntentBounds::new(rows, work, wakes)
            }
        }
    }

    /// Admits the configured owner against the installed schema.
    #[doc(hidden)]
    pub fn admit_owner<Schema: ApplicationSchema, Rule>(
        self,
        schema: &WorthQueryInstalledApplicationSchema<Schema>,
    ) -> Result<
        WorthQueryRecurringOwner<Schema, Rule>,
        WorthQueryAuthenticationAdapterAdmissionDenial,
    > {
        let adapter = self.owner.admit(schema, self.clock.clone())?;
        Ok(WorthQueryRecurringOwner {
            adapter: Arc::new(adapter),
            clock: self.clock,
            rule: PhantomData,
        })
    }
}

/// Fresh owner admission for each reconstruction and fire of rule `Rule`.
pub struct WorthQueryRecurringOwner<Schema, Rule> {
    adapter: Arc<WorthQueryAdmittedAuthenticationAdapter<Schema, WorthQueryLocalProcessPrincipal>>,
    clock: WorthQueryAdmissionClock,
    rule: PhantomData<fn() -> Rule>,
}

const OWNER_REQUEST_DEADLINE: Duration = Duration::from_secs(60);

impl<Schema, Rule> WorthQueryTemporalPrincipalSource<Schema>
    for WorthQueryRecurringOwner<Schema, Rule>
where
    Schema: ApplicationSchema + 'static,
    Rule: WorthQueryRecurringRuleIdentity,
{
    const SEMANTIC_IDENTITY: &'static str = Rule::PRINCIPAL_SOURCE;

    fn admit(
        &self,
    ) -> Result<WorthQueryTemporalPrincipalAdmission<Schema>, WorthQueryTemporalPrincipalFailure>
    {
        let scope = WorthQueryRequestScope::new(
            Some(self.clock.now() + OWNER_REQUEST_DEADLINE),
            WorthQueryCancellationSource::new().token(),
            self.clock.clone(),
        );
        let external = self.adapter.authenticate_local(&scope).map_err(|_| {
            WorthQueryTemporalPrincipalFailure::new(
                WorthQueryTemporalPrincipalFailureKind::AdmissionRejected,
                "Recurring operation refused.".to_owned(),
            )
        })?;
        Ok(WorthQueryTemporalPrincipalAdmission::new(external, scope))
    }
}
