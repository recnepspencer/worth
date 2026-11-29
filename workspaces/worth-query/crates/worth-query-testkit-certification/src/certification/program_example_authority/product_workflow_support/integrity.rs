use worth_query_decl::facade::application_schema::fragment::select_field;
use worth_query_host::facade::application_invariants::{
    CustomInvariantLeaseBudget, WorthQueryApplicationInvariantContext,
    WorthQueryApplicationInvariantEntity, WorthQueryApplicationInvariantError,
    WorthQueryApplicationInvariantFieldBinding, WorthQueryApplicationInvariantRule,
    WorthQueryApplicationInvariantSchemaResolver, WorthQueryApplicationInvariantScopePlanner,
    WorthQueryApplicationInvariantVerdict,
};

use super::schema::{TemporalHostSchema, TemporalIntent};

#[derive(Clone, Debug, Eq, PartialEq, worth_query_decl::facade::application_schema::WorthValue)]
#[worth_value(crate = "worth_query_decl::facade::application_schema")]
pub enum TemporalIntegrityRefusal {
    InvalidState {
        revision: Option<u64>,
        lifecycle: Option<String>,
    },
}

worth_query_decl::facade::worth_query_value_binding!(pub TemporalIntegrityRefusalBinding for TemporalIntegrityRefusal {
    identity: "worth.examples.temporal-integrity-refusal.v1", scalar: String,
    canonical: worth_query_decl::facade::application_schema::ValueDecodeBounds::new(1024, 128, 8, 8),
});

pub struct TemporalIntegrityRule {
    pub lifecycle:
        WorthQueryApplicationInvariantFieldBinding<TemporalHostSchema, TemporalIntent, String>,
    pub revision:
        WorthQueryApplicationInvariantFieldBinding<TemporalHostSchema, TemporalIntent, u64>,
}

pub fn resolve_rule(
    resolver: &WorthQueryApplicationInvariantSchemaResolver<'_, TemporalHostSchema>,
) -> Result<TemporalIntegrityRule, String> {
    Ok(TemporalIntegrityRule {
        lifecycle: resolver
            .typed_field(select_field::<_, _, _, String, _, _>(
                super::schema::TemporalModel,
                TemporalIntent,
                super::schema::IntentFacts,
                "IntentLifecycleField",
            ))
            .ok_or("temporal lifecycle field is not installed")?,
        revision: resolver
            .typed_field(select_field::<_, _, _, u64, _, _>(
                super::schema::TemporalModel,
                TemporalIntent,
                super::schema::IntentFacts,
                "IntentRevisionField",
            ))
            .ok_or("temporal revision field is not installed")?,
    })
}

impl WorthQueryApplicationInvariantRule<TemporalHostSchema> for TemporalIntegrityRule {
    type Refusal = TemporalIntegrityRefusal;
    type RefusalBinding = TemporalIntegrityRefusalBinding;
    type Scope = Vec<WorthQueryApplicationInvariantEntity<TemporalHostSchema, TemporalIntent>>;

    const USES_LEASE_BUDGET: bool = true;

    fn prepare_scope(
        &self,
        planner: &mut WorthQueryApplicationInvariantScopePlanner<'_, '_, TemporalHostSchema>,
    ) -> Result<Self::Scope, WorthQueryApplicationInvariantError<TemporalIntegrityRefusal>> {
        let budget = planner.lease_budget();
        self.prepare_under(planner, Some(budget))
    }

    fn evaluate(
        &self,
        context: &WorthQueryApplicationInvariantContext<'_, '_, TemporalHostSchema>,
        scope: &Self::Scope,
    ) -> Result<
        WorthQueryApplicationInvariantVerdict<TemporalIntegrityRefusal>,
        WorthQueryApplicationInvariantError<TemporalIntegrityRefusal>,
    > {
        let budget = context.lease_budget();
        self.evaluate_under(context, scope, Some(budget))
    }
}

impl TemporalIntegrityRule {
    pub fn prepare_under(
        &self,
        planner: &mut WorthQueryApplicationInvariantScopePlanner<'_, '_, TemporalHostSchema>,
        budget: Option<&dyn CustomInvariantLeaseBudget>,
    ) -> Result<
        <Self as WorthQueryApplicationInvariantRule<TemporalHostSchema>>::Scope,
        WorthQueryApplicationInvariantError<TemporalIntegrityRefusal>,
    > {
        if budget.is_some_and(|budget| !budget.checkpoint(0)) {
            return Err(WorthQueryApplicationInvariantError::Stopped);
        }
        let proposed = planner.proposed();
        let records = proposed
            .touched_entities(&self.lifecycle)
            .map_err(WorthQueryApplicationInvariantError::from)?;
        for record in &records {
            if budget.is_some_and(|budget| !budget.checkpoint(1)) {
                return Err(WorthQueryApplicationInvariantError::Stopped);
            }
            proposed
                .field(&self.lifecycle, record)
                .map_err(WorthQueryApplicationInvariantError::from)?;
            proposed
                .field(&self.revision, record)
                .map_err(WorthQueryApplicationInvariantError::from)?;
        }
        Ok(records)
    }
    pub fn evaluate_under(
        &self,
        context: &WorthQueryApplicationInvariantContext<'_, '_, TemporalHostSchema>,
        scope: &<Self as WorthQueryApplicationInvariantRule<TemporalHostSchema>>::Scope,
        budget: Option<&dyn CustomInvariantLeaseBudget>,
    ) -> Result<
        WorthQueryApplicationInvariantVerdict<TemporalIntegrityRefusal>,
        WorthQueryApplicationInvariantError<TemporalIntegrityRefusal>,
    > {
        if budget.is_some_and(|budget| !budget.checkpoint(0)) {
            return Err(WorthQueryApplicationInvariantError::Stopped);
        }
        let proposed = context.proposed();
        for record in scope {
            if budget.is_some_and(|budget| !budget.checkpoint(1)) {
                return Err(WorthQueryApplicationInvariantError::Stopped);
            }
            let lifecycle = proposed
                .field(&self.lifecycle, record)
                .map_err(WorthQueryApplicationInvariantError::from)?;
            let revision = proposed
                .field(&self.revision, record)
                .map_err(WorthQueryApplicationInvariantError::from)?;
            let valid = matches!(
                (revision, lifecycle.as_deref()),
                (Some(revision), Some("active" | "completed")) if revision > 0
            );
            if !valid {
                return Ok(WorthQueryApplicationInvariantVerdict::Violation(
                    TemporalIntegrityRefusal::InvalidState {
                        revision,
                        lifecycle,
                    },
                ));
            }
        }
        Ok(WorthQueryApplicationInvariantVerdict::Pass)
    }
}
