pub use std::future::Future;
pub use std::pin::pin;
pub use std::sync::Arc;
pub use std::task::{Context, Poll, Waker};
pub use std::time::Duration;
use worth_query_host::facade::declaration::application_schema::fragment::select_field;

pub use worth_query_host::facade::{admission, declaration, domain, primary_graph};

pub use super::schema::{
    ExecuteFinancial, FinancialHostSchema, FinancialInput, FinancialIntentResult,
    MarketObservation, RiskValueField,
};

worth_query_host::facade::worth_query_authentication_audience!(HostAudience);
worth_query_host::facade::worth_query_principal_issuer!(IssuerExampleIssuer);
worth_query_host::facade::worth_query_authentication_method!(TestMethod);

#[path = "adapters/conditional.rs"]
pub mod conditional;
pub use conditional::{
    FinancialGateController, FinancialPredicate, FinancialQuoteOutputState,
    QuoteOutputVersionProvider, QuoteToleranceComparator,
};

pub struct FinancialIntentProjector;

impl<Node>
    domain::WorthQueryTemporalIntentProjector<
        Node,
        worth_query_testkit_host::facade::host::adapters::CourtroomClock,
        FinancialIntentResult,
        FinancialInput,
    > for FinancialIntentProjector
{
    const SEMANTIC_IDENTITY: &'static str = "worth.query.financial.intent-projector";

    fn project(
        &self,
        row: &FinancialIntentResult,
    ) -> Result<
        domain::WorthQueryTemporalIntentCandidate<
            worth_query_testkit_host::facade::host::adapters::CourtroomClock,
            FinancialInput,
        >,
        domain::WorthQueryTemporalIntentProjectionFailure,
    > {
        let identity = domain::WorthQueryTemporalIntentIdentity::declare(row.identity.clone())
            .map_err(projection_failure)?;
        let input_identity =
            domain::WorthQueryTemporalOperationInputIdentity::declare(row.input.clone())
                .map_err(projection_failure)?;
        // Every part that makes the wake the same intent goes into the relation.
        let idempotency = domain::WorthQueryTemporalIntentIdempotencyRelation::declare(&(
            &row.identity,
            row.revision,
            &row.input,
        ))
        .map_err(|denial| projection_failure(format!("{denial:?}")))?;
        let input = FinancialInput(row.input.clone());
        let due = domain::WorthQueryClockCoordinate::from_nanoseconds(row.due);
        match row.lifecycle.as_str() {
            "active" => domain::WorthQueryTemporalIntentCandidate::active::<
                declaration::application_schema::StringApplicationValueBinding,
            >(
                identity,
                row.identity.clone(),
                row.revision,
                due,
                input,
                input_identity,
                idempotency,
            ),
            "cancelled" => domain::WorthQueryTemporalIntentCandidate::cancelled::<
                declaration::application_schema::StringApplicationValueBinding,
            >(
                identity,
                row.identity.clone(),
                row.revision,
                due,
                input,
                input_identity,
                idempotency,
            ),
            _ => domain::WorthQueryTemporalIntentCandidate::completed::<
                declaration::application_schema::StringApplicationValueBinding,
            >(
                identity,
                row.identity.clone(),
                row.revision,
                due,
                input,
                input_identity,
                idempotency,
            ),
        }
        .map_err(|denial| projection_failure(format!("{denial:?}")))
    }
}

pub fn projection_failure(
    detail: impl Into<String>,
) -> domain::WorthQueryTemporalIntentProjectionFailure {
    domain::WorthQueryTemporalIntentProjectionFailure::new(
        domain::WorthQueryTemporalIntentProjectionFailureKind::InvalidIdentity,
        detail,
    )
}

pub struct FinancialInvoker;

impl
    primary_graph::WorthQueryTemporalOperationInvoker<
        FinancialHostSchema,
        ExecuteFinancial,
        FinancialInput,
        MarketObservation,
    > for FinancialInvoker
{
    const SEMANTIC_IDENTITY: &'static str = "worth.query.financial.invoker";
    type Projection =
        primary_graph::WorthQueryInvariantMutationTarget<FinancialHostSchema, MarketObservation>;

    fn preconditions(
        &self,
        _input: &FinancialInput,
    ) -> worth_query_host::facade::declaration::application_schema::TypedMutationPreconditions<
        FinancialHostSchema,
        ExecuteFinancial,
        MarketObservation,
    > {
        Default::default()
    }

    fn project(
        &self,
        _input: &FinancialInput,
        reader: &mut primary_graph::WorthQueryApplicationOperationInvariantProjectionReader<
            '_,
            '_,
            FinancialHostSchema,
            ExecuteFinancial,
        >,
        scope: &primary_graph::WorthQueryInvariantEntityIdentity<
            FinancialHostSchema,
            MarketObservation,
        >,
    ) -> Result<Self::Projection, primary_graph::WorthQueryTemporalInvocationFailure> {
        reader
            .decision_field(
                scope,
                select_field::<_, _, _, u64, _, _>(
                    super::schema::FinancialModel,
                    MarketObservation,
                    super::schema::RiskFacts,
                    "RiskValueField",
                ),
            )
            .map_err(|denial| {
                primary_graph::WorthQueryTemporalInvocationFailure::new(
                    primary_graph::WorthQueryTemporalInvocationFailureKind::ProjectionRejected,
                    denial.to_string(),
                )
            })?;
        reader.mutation_target(scope).map_err(|detail| {
            primary_graph::WorthQueryTemporalInvocationFailure::new(
                primary_graph::WorthQueryTemporalInvocationFailureKind::ProjectionRejected,
                detail.to_string(),
            )
        })
    }

    fn apply(
        &self,
        input: FinancialInput,
        target: Self::Projection,
        effects: &mut primary_graph::WorthQueryApplicationEffectProgramBuilder<
            FinancialHostSchema,
            ExecuteFinancial,
            FinancialInput,
            MarketObservation,
        >,
    ) -> Result<(), primary_graph::WorthQueryTemporalInvocationFailure> {
        let target = effects
            .projected_entity(&target)
            .map_err(invocation_failure)?;
        let value = input.0.parse::<u64>().unwrap_or_default();
        effects
            .write_field(
                &target,
                select_field::<_, _, _, u64, _, _>(
                    super::schema::FinancialModel,
                    MarketObservation,
                    super::schema::RiskFacts,
                    "RiskValueField",
                ),
                value,
            )
            .map_err(invocation_failure)?;
        Ok(())
    }
}

pub fn invocation_failure(
    denial: impl std::fmt::Display,
) -> primary_graph::WorthQueryTemporalInvocationFailure {
    primary_graph::WorthQueryTemporalInvocationFailure::new(
        primary_graph::WorthQueryTemporalInvocationFailureKind::InvocationRejected,
        denial.to_string(),
    )
}

pub struct FinancialIdentityAdapter;

impl admission::authenticated_principal::WorthQueryAuthenticationAdapter
    for FinancialIdentityAdapter
{
    type Credential = ();

    fn configuration_identity(&self) -> &str {
        "worth-query-financial-courtroom-adapter-v1"
    }

    fn validate<'a>(
        &'a self,
        _credential: (),
        _scope: &'a admission::authenticated_principal::WorthQueryRequestScope,
    ) -> admission::authenticated_principal::WorthQueryAuthenticationFuture<'a> {
        Box::pin(async move {
            let now = worth_execution::time::system_time_sampler()
                .system_time()
                .unwrap();
            admission::authenticated_principal::WorthQueryValidatedExternalPrincipal::new(
                worth_query_host::facade::declaration::authentication::WorthQueryExternalPrincipalIdentity::new(
                    IssuerExampleIssuer,
                    "financial-courtroom",
                ).unwrap(),
                admission::authenticated_principal::WorthQueryAuthenticationAudience::of(HostAudience),
                admission::authenticated_principal::WorthQueryAuthenticationMethod::of(TestMethod),
                now,
                now + Duration::from_secs(3600),
                Vec::new(),
            ).map_err(|_| admission::authenticated_principal::WorthQueryAuthenticationAdapterFailure::new(
                admission::authenticated_principal::WorthQueryAuthenticationAdapterFailureKind::ProtocolViolation,
            ))
        })
    }
}

pub fn request_scope() -> admission::authenticated_principal::WorthQueryRequestScope {
    let cancellation = admission::authenticated_principal::WorthQueryCancellationSource::new();
    admission::authenticated_principal::WorthQueryRequestScope::new(
        Some(worth_query_host::facade::admission::authenticated_principal::WorthQueryAdmissionClock::system().now() + Duration::from_secs(60)),
        cancellation.token(), worth_query_host::facade::admission::authenticated_principal::WorthQueryAdmissionClock::system())
}

pub use worth_harness::tooling::future_driver::block_on;

pub type FinancialAuthentication =
    admission::authenticated_principal::WorthQueryAdmittedAuthenticationAdapter<
        FinancialHostSchema,
        FinancialIdentityAdapter,
    >;

pub fn admitted_identity_adapter(
    schema: &domain::WorthQueryInstalledApplicationSchema<FinancialHostSchema>,
) -> FinancialAuthentication {
    admission::authenticated_principal::admit_authentication_adapter(
        schema,
        admission::authenticated_principal::WorthQueryAuthenticationAdapterAdmission::new(
            admission::authenticated_principal::WorthQueryAuthenticationAudience::of(HostAudience),
            admission::authenticated_principal::WorthQueryAuthenticationMethod::of(TestMethod), worth_query_host::facade::admission::authenticated_principal::WorthQueryAdmissionClock::system()),
        FinancialIdentityAdapter,
    )
    .unwrap()
}

pub struct FinancialPrincipalSource(pub Arc<FinancialAuthentication>);

impl primary_graph::WorthQueryTemporalPrincipalSource<FinancialHostSchema>
    for FinancialPrincipalSource
{
    const SEMANTIC_IDENTITY: &'static str = "worth.query.financial.principal-source";

    fn admit(
        &self,
    ) -> Result<
        primary_graph::WorthQueryTemporalPrincipalAdmission<FinancialHostSchema>,
        primary_graph::WorthQueryTemporalPrincipalFailure,
    > {
        let scope = request_scope();
        let external = block_on(self.0.authenticate((), &scope)).map_err(|denial| {
            primary_graph::WorthQueryTemporalPrincipalFailure::new(
                primary_graph::WorthQueryTemporalPrincipalFailureKind::AdmissionRejected,
                format!("{denial:?}"),
            )
        })?;
        Ok(primary_graph::WorthQueryTemporalPrincipalAdmission::new(
            external, scope,
        ))
    }
}

impl worth_query_host::facade::declaration::application_schema::OperationWrites<ExecuteFinancial>
    for RiskValueField
{
}
