//! Local authentication for checkpoint fixture requests.
use super::*;
use std::future::Future;
use std::pin::pin;
use std::task::{Context, Poll, Waker};
use std::time::Duration;
use worth_query_host::facade::declaration::authentication::WorthQueryExternalPrincipalIdentity;

worth_query_decl::facade::worth_query_authentication_method!(LocalMethod);
worth_query_decl::facade::worth_query_authentication_audience!(CheckpointAudience);
worth_query_decl::facade::worth_query_authentication_audience!(NeutralHistoryAudience);
worth_query_decl::facade::worth_query_principal_issuer!(CheckpointInvalidLocalIssuer);
worth_query_decl::facade::worth_query_principal_issuer!(NeutralHistoryInvalidLocalIssuer);

#[derive(Clone, Copy)]
pub(in super::super) enum FixtureAuthenticationRealm {
    Checkpoint,
    NeutralHistory,
}

impl FixtureAuthenticationRealm {
    fn audience(self) -> authentication::WorthQueryAuthenticationAudience {
        match self {
            Self::Checkpoint => {
                authentication::WorthQueryAuthenticationAudience::of(CheckpointAudience)
            }
            Self::NeutralHistory => {
                authentication::WorthQueryAuthenticationAudience::of(NeutralHistoryAudience)
            }
        }
    }

    fn configuration_identity(self) -> &'static str {
        match self {
            Self::Checkpoint => "worth.query.certification.checkpoint-authentication.v1",
            Self::NeutralHistory => "worth.query.certification.neutral-history-authentication.v1",
        }
    }

    pub(in super::super) fn external_identity(self) -> WorthQueryExternalPrincipalIdentity {
        match self {
            Self::Checkpoint => WorthQueryExternalPrincipalIdentity::new(
                CheckpointInvalidLocalIssuer,
                "model-owner",
            ),
            Self::NeutralHistory => WorthQueryExternalPrincipalIdentity::new(
                NeutralHistoryInvalidLocalIssuer,
                "model-owner",
            ),
        }
        .unwrap()
    }
}

struct LocalIdentityAdapter(FixtureAuthenticationRealm);
struct LocalCredential;

// Count proofs can run slowly. A year still fits the admission clock's
// monotone deadline on every supported platform.
const PRINCIPAL_VALIDITY: Duration = Duration::from_secs(365 * 24 * 60 * 60);

impl authentication::WorthQueryAuthenticationAdapter for LocalIdentityAdapter {
    type Credential = LocalCredential;

    fn configuration_identity(&self) -> &str {
        self.0.configuration_identity()
    }

    fn validate<'a>(
        &'a self,
        _: Self::Credential,
        scope: &'a authentication::WorthQueryRequestScope,
    ) -> authentication::WorthQueryAuthenticationFuture<'a> {
        Box::pin(async move {
            let now = scope.clock().sampler().system_time()
                .expect("the fixture admission clock supplies wall time");
            authentication::WorthQueryValidatedExternalPrincipal::new(
                self.0.external_identity(),
                self.0.audience(),
                authentication::WorthQueryAuthenticationMethod::of(LocalMethod),
                now,
                now + PRINCIPAL_VALIDITY,
                Vec::new(),
            )
            .map_err(|_| {
                authentication::WorthQueryAuthenticationAdapterFailure::new(
                    authentication::WorthQueryAuthenticationAdapterFailureKind::ProtocolViolation,
                )
            })
        })
    }
}

pub(in super::super) fn external_identity() -> WorthQueryExternalPrincipalIdentity {
    FixtureAuthenticationRealm::Checkpoint.external_identity()
}

pub(in super::super) fn authenticate<Schema: ApplicationSchema + 'static>(
    application: &primary_graph::WorthQueryPrimaryGraphApplicationRuntime<Schema>,
) -> (
    authentication::WorthQueryRequestScope,
    authentication::WorthQueryAuthenticatedExternalPrincipal<Schema>,
) {
    authenticate_in_realm(
        application,
        FixtureAuthenticationRealm::Checkpoint,
        authentication::WorthQueryAdmissionClock::system(),
    )
}

pub(in super::super) fn authenticate_in_realm<Schema: ApplicationSchema + 'static>(
    application: &primary_graph::WorthQueryPrimaryGraphApplicationRuntime<Schema>,
    realm: FixtureAuthenticationRealm,
    clock: authentication::WorthQueryAdmissionClock,
) -> (
    authentication::WorthQueryRequestScope,
    authentication::WorthQueryAuthenticatedExternalPrincipal<Schema>,
) {
    let cancellation = authentication::WorthQueryCancellationSource::new();
    // Fixture law: a request carries a deadline only when the deadline is the fact under test.
    let scope =
        authentication::WorthQueryRequestScope::new(None, cancellation.token(), clock.clone());
    let adapter = authentication::admit_authentication_adapter(
        application.installed_schema(),
        authentication::WorthQueryAuthenticationAdapterAdmission::new(
            realm.audience(),
            authentication::WorthQueryAuthenticationMethod::of(LocalMethod),
            clock,
        ),
        LocalIdentityAdapter(realm),
    )
    .unwrap();
    let principal = block_on(adapter.authenticate(LocalCredential, &scope)).unwrap();
    (scope, principal)
}

fn block_on<Output>(future: impl Future<Output = Output>) -> Output {
    let mut future = pin!(future);
    let mut context = Context::from_waker(Waker::noop());
    match future.as_mut().poll(&mut context) {
        Poll::Ready(output) => output,
        Poll::Pending => panic!("the local authentication completes synchronously"),
    }
}

#[cfg(test)]
mod serial {
    use super::*;
    #[test]
    fn fixture_principal_expiry_fits_the_admission_clock() {
        let cancellation = authentication::WorthQueryCancellationSource::new();
        let scope = authentication::WorthQueryRequestScope::new(None, cancellation.token(), worth_query_host::facade::admission::authenticated_principal::WorthQueryAdmissionClock::system());
        let principal = block_on(authentication::WorthQueryAuthenticationAdapter::validate(
            &LocalIdentityAdapter(FixtureAuthenticationRealm::Checkpoint),
            LocalCredential,
            &scope,
        ))
        .unwrap();
        let remaining = principal
            .expires_at()
            .duration_since(scope.clock().sampler().system_time().unwrap())
            .unwrap();
        let monotonic_deadline = scope.clock().now().checked_add(remaining).unwrap();
        assert!(!scope.clock().deadline_at(monotonic_deadline).is_elapsed());
    }
}
