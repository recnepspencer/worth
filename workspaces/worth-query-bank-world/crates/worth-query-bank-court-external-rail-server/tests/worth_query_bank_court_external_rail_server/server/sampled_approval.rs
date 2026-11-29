//! The Bank approval installer observes the injected runtime clock and request time.
use std::{
    future::Future,
    sync::Arc,
    task::{Context, Poll, Waker},
    time::Duration,
};

use bank_domain::schema::BankSchema;
use bank_server::{
    install_approval_authentication, BankApprovalAuthenticationConfiguration,
    BankApprovalCredential,
};
use worth_foundational::facade::CanonicalDigestId;

use worth_query_host::facade::runtime::time::{ControlledTime, TimeSampler};
use worth_query_host::facade::{
    admission::{
        authenticated_principal::{
            WorthQueryAuthenticationDenialKind, WorthQueryCancellationSource,
            WorthQueryLocalProcessPrincipal, WorthQueryRequestInterruption, WorthQueryRequestScope,
        },
        authentication_event::{
            WorthQueryAuthenticationEventChallenge, WorthQueryAuthenticationEventDenial,
            WorthQueryAuthenticationEventFuture, WorthQueryAuthenticationEventIntent,
            WorthQueryAuthenticationEventVerifier, WorthQueryAuthenticationEventVerifierFailure,
        },
    },
    declaration::{
        application_schema::fragment::declare, authentication::WorthQueryExternalPrincipalIdentity,
    },
    domain::{
        WorthQueryInstallationAdmissionProfile, WorthQueryInstallationGeneration,
        WorthQueryInstallationRuntimeIdentity, WorthQueryInstalledPackageIndex,
        WorthQueryPortableDomainIdentity, WorthQueryPortableDomainPackage,
    },
    primary_graph::WorthQueryRuntimeClock,
};

worth_query_host::facade::worth_query_principal_issuer!(Issuer);
worth_query_host::facade::worth_query_authentication_audience!(Bank);
worth_query_host::facade::worth_query_authentication_method!(LocalApproval);

#[test]
fn bank_approval_age_and_scope_follow_the_installed_boot() {
    let time = Arc::new(ControlledTime::at_unix_secs(100));
    let sampler = Arc::new(TimeSampler::new(time.clone()));
    let clock = WorthQueryRuntimeClock::new(sampler.clone());
    let package = WorthQueryPortableDomainPackage::new(WorthQueryPortableDomainIdentity::new(
        "WORTH.bank",
        1,
        0,
    ))
    .application_schema(declare(BankSchema).unwrap())
    .validate()
    .unwrap();
    let admitted = WorthQueryInstallationAdmissionProfile::new("support-v1", "config-v1")
        .admit(package)
        .unwrap();
    let index = WorthQueryInstalledPackageIndex::build(
        WorthQueryInstallationRuntimeIdentity::fresh(),
        WorthQueryInstallationGeneration::initial(),
        [admitted],
    )
    .unwrap();
    let schema = index
        .bind_application_schema(declare(BankSchema).unwrap())
        .unwrap();
    assert!(Arc::ptr_eq(clock.sampler(), &sampler));
    let request_clock = clock.admission_clock();
    let scope = WorthQueryRequestScope::new(
        Some(request_clock.now() + Duration::from_secs(120)),
        WorthQueryCancellationSource::new().token(),
        request_clock.clone(),
    );
    let adapter = WorthQueryLocalProcessPrincipal::new(
        WorthQueryExternalPrincipalIdentity::new(Issuer, "approve-payment").unwrap(),
        Bank,
        LocalApproval,
        Duration::from_secs(180),
    )
    .unwrap()
    .admit(&schema, request_clock.clone())
    .unwrap();
    let principal = adapter.authenticate_local(&scope).unwrap();
    time.set_wall_available(false);
    assert!(matches!(
        adapter.authenticate_local(&scope).err().unwrap().kind(),
        WorthQueryAuthenticationDenialKind::ClockUnavailable(_),
    ));
    time.set_wall_available(true);
    let approval = install_approval_authentication(
        &schema,
        BankApprovalAuthenticationConfiguration::new(PaymentFactor),
        &clock,
    )
    .unwrap();
    let intent = WorthQueryAuthenticationEventIntent::new(
        "workflow-approval-signature",
        CanonicalDigestId::new([1; 32]),
        CanonicalDigestId::new([2; 32]),
    )
    .unwrap();
    let issue = || {
        complete_approval(approval.authenticate(
            BankApprovalCredential::new(b"authorize".to_vec()),
            &principal,
            intent.clone(),
            &scope,
        ))
        .unwrap()
    };

    let event = issue();
    time.advance(Duration::from_secs(60));
    assert!(!principal.is_expired());
    assert_eq!(
        approval
            .consume_for_signing(&event, &principal, &intent, &scope)
            .err(),
        Some(WorthQueryAuthenticationEventDenial::EventExpired),
    );

    let event = issue();
    time.reboot_epoch();
    assert_eq!(
        scope.interruption(),
        Some(WorthQueryRequestInterruption::DeadlineExceeded)
    );
    assert_eq!(
        approval
            .consume_for_signing(&event, &principal, &intent, &scope)
            .err(),
        Some(WorthQueryAuthenticationEventDenial::PrincipalExpired),
    );
}

struct PaymentFactor;

impl WorthQueryAuthenticationEventVerifier for PaymentFactor {
    type Credential = BankApprovalCredential;

    fn configuration_identity(&self) -> &str {
        "bank.sampled-approval-test.v1"
    }

    fn verify<'a>(
        &'a self,
        credential: BankApprovalCredential,
        challenge: &'a WorthQueryAuthenticationEventChallenge,
        _scope: &'a WorthQueryRequestScope,
    ) -> WorthQueryAuthenticationEventFuture<'a> {
        let valid = credential.as_bytes() == b"authorize"
            && challenge.intent().purpose() == "workflow-approval-signature";
        Box::pin(std::future::ready(valid.then_some(()).ok_or(
            WorthQueryAuthenticationEventVerifierFailure::CredentialRejected,
        )))
    }
}

fn complete_approval<F: Future>(future: F) -> F::Output {
    let mut future = std::pin::pin!(future);
    match future
        .as_mut()
        .poll(&mut Context::from_waker(Waker::noop()))
    {
        Poll::Ready(result) => result,
        Poll::Pending => panic!("the installed test factor responds without I/O"),
    }
}
