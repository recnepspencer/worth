pub mod clock;
pub mod predicate;

use std::sync::Arc;
use worth_query_decl::facade::application_schema::fragment::select_field;

use std::time::Duration;

use worth_query_host::facade::{admission, declaration, domain, primary_graph};

use super::contract::TemporalReadyNode;
use super::schema::{
    ExecuteTemporal, IntentQueryResult, TemporalExecutionEffect, TemporalExecutionNotice,
    TemporalHostSchema, TemporalInput, TemporalIntent,
};

pub use clock::{ClockController, ClockSource, ExampleClock};
pub use predicate::Predicate;

worth_query_decl::facade::worth_query_authentication_method!(ExampleMethod);
worth_query_decl::facade::worth_query_authentication_audience!(HostAudience);
worth_query_decl::facade::worth_query_principal_issuer!(IssuerExampleIssuer);

pub struct IntentProjector;

impl
    domain::WorthQueryTemporalIntentProjector<
        TemporalReadyNode,
        ExampleClock,
        IntentQueryResult,
        TemporalInput,
    > for IntentProjector
{
    const SEMANTIC_IDENTITY: &'static str = "worth.query.example.product.projector";

    fn project(
        &self,
        row: &IntentQueryResult,
    ) -> Result<
        domain::WorthQueryTemporalIntentCandidate<ExampleClock, TemporalInput>,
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
        domain::WorthQueryTemporalIntentCandidate::active::<
            declaration::application_schema::StringApplicationValueBinding,
        >(
            identity,
            row.identity.clone(),
            row.revision,
            domain::WorthQueryClockCoordinate::from_nanoseconds(row.due),
            TemporalInput(row.input.clone()),
            input_identity,
            idempotency,
        )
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

pub struct Invoker;

impl
    primary_graph::WorthQueryTemporalOperationInvoker<
        TemporalHostSchema,
        ExecuteTemporal,
        TemporalInput,
        TemporalIntent,
    > for Invoker
{
    const SEMANTIC_IDENTITY: &'static str = "worth.query.example.product.invoker";
    type Projection = (
        primary_graph::WorthQueryInvariantMutationTarget<TemporalHostSchema, TemporalIntent>,
        String,
    );

    fn preconditions(
        &self,
        _input: &TemporalInput,
    ) -> worth_query_host::facade::declaration::application_schema::TypedMutationPreconditions<
        TemporalHostSchema,
        ExecuteTemporal,
        TemporalIntent,
    > {
        Default::default()
    }

    fn project(
        &self,
        _input: &TemporalInput,
        reader: &mut primary_graph::WorthQueryApplicationOperationInvariantProjectionReader<
            '_,
            '_,
            TemporalHostSchema,
            ExecuteTemporal,
        >,
        scope: &primary_graph::WorthQueryInvariantEntityIdentity<
            TemporalHostSchema,
            TemporalIntent,
        >,
    ) -> Result<Self::Projection, primary_graph::WorthQueryTemporalInvocationFailure> {
        reader
            .require_decision_field(
                scope,
                select_field::<_, _, _, String, _, _>(
                    super::schema::TemporalModel,
                    TemporalIntent,
                    super::schema::IntentFacts,
                    "IntentIdentityField",
                ),
            )
            .map_err(invocation_projection_failure)?;
        let identity = reader
            .decision_field(
                scope,
                select_field::<_, _, _, String, _, _>(
                    super::schema::TemporalModel,
                    TemporalIntent,
                    super::schema::IntentFacts,
                    "IntentIdentityField",
                ),
            )
            .map_err(invocation_projection_failure)?
            .ok_or_else(|| {
                primary_graph::WorthQueryTemporalInvocationFailure::new(
                    primary_graph::WorthQueryTemporalInvocationFailureKind::ProjectionRejected,
                    "required temporal identity was absent",
                )
            })?;
        reader
            .decision_field(
                scope,
                select_field::<_, _, _, String, _, _>(
                    super::schema::TemporalModel,
                    TemporalIntent,
                    super::schema::IntentFacts,
                    "IntentEffectField",
                ),
            )
            .map_err(invocation_projection_failure)?;
        let target = reader.mutation_target(scope).map_err(|detail| {
            primary_graph::WorthQueryTemporalInvocationFailure::new(
                primary_graph::WorthQueryTemporalInvocationFailureKind::ProjectionRejected,
                detail.to_string(),
            )
        })?;
        Ok((target, identity))
    }

    fn apply(
        &self,
        input: TemporalInput,
        (target, identity): Self::Projection,
        effects: &mut primary_graph::WorthQueryApplicationEffectProgramBuilder<
            TemporalHostSchema,
            ExecuteTemporal,
            TemporalInput,
            TemporalIntent,
        >,
    ) -> Result<(), primary_graph::WorthQueryTemporalInvocationFailure> {
        let target = effects
            .projected_entity(&target)
            .map_err(invocation_execution_failure)?;
        effects
            .write_field(
                &target,
                select_field::<_, _, _, String, _, _>(
                    super::schema::TemporalModel,
                    TemporalIntent,
                    super::schema::IntentFacts,
                    "IntentEffectField",
                ),
                input.0,
            )
            .map_err(invocation_execution_failure)?;
        effects
            .emit(
                TemporalExecutionEffect::reference(),
                TemporalExecutionNotice { identity },
            )
            .map_err(invocation_execution_failure)
    }
}

pub fn invocation_projection_failure(
    denial: impl ToString,
) -> primary_graph::WorthQueryTemporalInvocationFailure {
    primary_graph::WorthQueryTemporalInvocationFailure::new(
        primary_graph::WorthQueryTemporalInvocationFailureKind::ProjectionRejected,
        denial.to_string(),
    )
}

pub fn invocation_execution_failure(
    denial: impl ToString,
) -> primary_graph::WorthQueryTemporalInvocationFailure {
    primary_graph::WorthQueryTemporalInvocationFailure::new(
        primary_graph::WorthQueryTemporalInvocationFailureKind::InvocationRejected,
        denial.to_string(),
    )
}

pub struct PrincipalSource {
    pub adapter: Arc<
        admission::authenticated_principal::WorthQueryAdmittedAuthenticationAdapter<
            TemporalHostSchema,
            IdentityAdapter,
        >,
    >,
}

impl PrincipalSource {
    pub fn new(
        adapter: admission::authenticated_principal::WorthQueryAdmittedAuthenticationAdapter<
            TemporalHostSchema,
            IdentityAdapter,
        >,
    ) -> Self {
        Self {
            adapter: Arc::new(adapter),
        }
    }
}

impl primary_graph::WorthQueryTemporalPrincipalSource<TemporalHostSchema> for PrincipalSource {
    const SEMANTIC_IDENTITY: &'static str = "worth.query.example.product.principal-source";

    fn admit(
        &self,
    ) -> Result<
        primary_graph::WorthQueryTemporalPrincipalAdmission<TemporalHostSchema>,
        primary_graph::WorthQueryTemporalPrincipalFailure,
    > {
        let scope = request_scope();
        let external = block_on(self.adapter.authenticate((), &scope)).map_err(|denial| {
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

pub struct IdentityAdapter;

impl admission::authenticated_principal::WorthQueryAuthenticationAdapter for IdentityAdapter {
    type Credential = ();

    fn configuration_identity(&self) -> &str {
        "worth-query-product-example-adapter-v1"
    }

    fn validate<'a>(
        &'a self,
        _credential: Self::Credential,
        _scope: &'a admission::authenticated_principal::WorthQueryRequestScope,
    ) -> admission::authenticated_principal::WorthQueryAuthenticationFuture<'a> {
        Box::pin(async move {
            let now = worth_execution::time::system_time_sampler()
                .system_time()
                .unwrap();
            admission::authenticated_principal::WorthQueryValidatedExternalPrincipal::new(
                worth_query_host::facade::declaration::authentication::WorthQueryExternalPrincipalIdentity::new(
                    IssuerExampleIssuer,
                    "product-example",
                )
                .expect("the example external identity is valid"),
                admission::authenticated_principal::WorthQueryAuthenticationAudience::of(HostAudience),
                admission::authenticated_principal::WorthQueryAuthenticationMethod::of(ExampleMethod),
                now,
                now + Duration::from_secs(3_600),
                Vec::new(),
            )
            .map_err(|_| {
                admission::authenticated_principal::WorthQueryAuthenticationAdapterFailure::new(
                    admission::authenticated_principal::WorthQueryAuthenticationAdapterFailureKind::ProtocolViolation,
                )
            })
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
