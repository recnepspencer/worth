//! The domain edit and canonical completion share the same performed World original.
use super::*;
use dispatch::{
    inbound_action::AtomicNoticeIntent,
    inbound_source::AtomicNotice,
    notify::NotifyAccountBalance,
    schema::{DispatchIdentityBinding, ExternalMapping, Principal},
};
use worth_query_decl::facade::application_schema::{
    ApplicationBindingContext, ApplicationPrincipalBindingRef, U64ApplicationValueBinding,
};
use worth_query_host::facade::runtime::time::TimeSampler;
use worth_query_host::facade::{
    admission::authenticated_principal::{
        WorthQueryAdmissionClock, WorthQueryAuthenticatedExternalPrincipal,
    },
    application_entry::WorthQueryApplicationInboundOccurrencesExt,
    primary_graph::WorthQueryInboundVerifierInstallationDenial,
    PrincipalModel,
};

struct DispatchPrincipalModel;

impl PrincipalModel<DispatchHomeSchema> for DispatchPrincipalModel {
    type Context = Self;
}

impl ApplicationBindingContext<DispatchHomeSchema> for DispatchPrincipalModel {
    type PrincipalBinding = DispatchIdentityBinding;
    type Mapping = ExternalMapping;
    type Principal = Principal;
    type PrincipalIdentity = u64;
    type PrincipalIdentityBinding = U64ApplicationValueBinding;
    type IdempotencyKey = u64;
    type DenialBinding = dispatch::notify::BalanceDenialBinding;
    const IDEMPOTENCY_IDENTITY: &'static str = "worth.query.host.dispatch-home.court.v1";

    fn principal_binding() -> ApplicationPrincipalBindingRef<
        DispatchHomeSchema,
        DispatchIdentityBinding,
        ExternalMapping,
        Principal,
        u64,
        U64ApplicationValueBinding,
    > {
        DispatchIdentityBinding::reference()
    }
}

#[test]
fn atomic_inbound_domain_edit_and_marker_land_together_before_duplicates_are_completed() {
    let owners = Owners::new();
    let lease = checkpoint_capture::lease(128 << 20);
    let execution = worth_execution::ExecutionRequest::leased(&lease);
    let (home, rail) = owners.open(execution, true, &[Outcome::Acknowledged]);
    let (_, scope) = pending_support::scope();
    let application = home.primary_graph();
    let outbox = application
        .installed_schema()
        .installed_operation(AtomicNotice::reference())
        .unwrap();
    let principal =
        identity::inspection_authentication::authenticate(application.installed_schema(), &scope);
    let verifier = Arc::new(PinnedVerifier::new("atomic-callback-audience"));
    assert!(matches!(
        application.install_inbound_occurrence_verifier(&outbox, verifier.clone()),
        Err(WorthQueryInboundVerifierInstallationDenial::CompletionOperationMismatch)
    ));
    let key = 42;
    let route = install_atomic_route(&home, verifier.clone(), key, signed_balance);
    let balance = 1234;
    let effect = emit_notice(&home, AtomicNoticeIntent(balance), balance, &scope);
    let body = route.message(&owners, &effect, 81);
    let later = route.message(&owners, &effect, 82);

    let pause = application
        .world_operation_control_for_test()
        .pause_before_product_compare_for_test(NonZeroUsize::new(1).unwrap());
    let receipt = std::thread::scope(|threads| {
        let worker = threads.spawn(|| {
            application
                .inbound_occurrences()
                .receive(&route.handle, &body, &scope)
                .execute()
        });
        let reached = pause.wait_until_reached(Duration::from_secs(20));
        let terminal_before = application.observe_inbound_terminal(&route.handle, effect.token);
        let (sender, receiver) = std::sync::mpsc::sync_channel(1);
        let handle = &route.handle;
        let body = &body;
        let scope = &scope;
        threads.spawn(move || {
            let receipt = application
                .inbound_occurrences()
                .receive(handle, body, scope)
                .execute();
            sender.send(receipt).unwrap();
        });
        let duplicate = receiver.recv_timeout(Duration::from_secs(10));
        pause.release();
        let receipt = worker.join().unwrap().unwrap();
        assert!(
            reached,
            "the combined proposal reached World compare, receipt: {:?}, pending: {:?}",
            receipt.posture(),
            receipt.pending_reason()
        );
        assert!(
            terminal_before.is_none(),
            "Native alone does not settle inbound"
        );
        assert_eq!(
            duplicate
                .expect("duplicate returns while World compare is paused")
                .unwrap()
                .posture(),
            Posture::AlreadyAccepted,
        );
        receipt
    });
    assert_eq!(
        receipt.posture(),
        Posture::Performed,
        "pending reason: {:?}, terminal recorded: {}, rail contacts: {}",
        receipt.pending_reason(),
        application
            .observe_inbound_terminal(&route.handle, effect.token)
            .is_some(),
        rail.contacts().len()
    );
    let (_, _, completion_attempt) = terminal(&home, &route, &effect);
    assert_eq!(
        receive(&home, &route, &later),
        Ok(Posture::AlreadyCompleted)
    );

    // Independently read the original mutation receipt with the same message
    // key. A separate marker commit would have a different World attempt.
    let replay = home
        .session(&principal)
        .authority()
        .with_command::<DispatchPrincipalModel, _>(|request, phase, program, binding| {
            program
                .installed_schema()
                .principal_binding(binding)
                .unwrap();
            request
                .advanced()
                .mutate(NotifyAccountBalance { balance })
                .without_source()
                .idempotency(&key)
                .with_transport_idempotency(
                    [81; 32],
                    super::super::source_controls::signed_meaning(
                        std::str::from_utf8(&body).unwrap(),
                    ),
                )
                .execute_in_program_in_advancement(phase, program)
        })
        .unwrap()
        .unwrap();
    let WorthQueryApplicationMutationOutcome::RecoveredCommitted(domain) = replay else {
        panic!("expected the original domain receipt: {replay:?}");
    };
    assert_eq!(domain.attempt_identity().ordinal(), completion_attempt);
    assert!(
        domain.changed_record_count()
            > domain.semantic_result().semantic().created_entities().len(),
        "the combined original changed the existing account"
    );
    assert_eq!(owners.handlers.load(Ordering::SeqCst), 2);
    assert_eq!(
        rail.contacts()
            .iter()
            .filter(|contact| contact.effect == effect.token)
            .count(),
        1,
        "the original dispatch contacts its rail exactly once"
    );
    let committed = terminal(&home, &route, &effect);
    close(home, &execution);

    let (reopened, rail) = owners.open(execution, false, &[]);
    let route = install_atomic_route(&reopened, verifier, key, signed_balance);
    assert_eq!(terminal(&reopened, &route, &effect), committed);
    assert_eq!(
        receive(&reopened, &route, &body),
        Ok(Posture::AlreadyCompleted)
    );
    assert_eq!(owners.handlers.load(Ordering::SeqCst), 2);
    assert!(rail.contacts().is_empty());
    close(reopened, &execution);
}

#[test]
fn a_refused_duplicate_installation_keeps_the_original_completion_mapping() {
    let owners = Owners::new();
    let lease = checkpoint_capture::lease(128 << 20);
    let execution = worth_execution::ExecutionRequest::leased(&lease);
    let (home, _) = owners.open(execution, true, &[Outcome::Acknowledged]);
    let (_, scope) = pending_support::scope();
    let verifier = Arc::new(PinnedVerifier::new("atomic-callback-audience"));
    let route = install_atomic_route(&home, verifier.clone(), 43, signed_balance);
    let outbox = home
        .runtime()
        .installed_schema()
        .installed_operation(AtomicNotice::reference())
        .unwrap();
    let refused = home
        .inbound()
        .install_with_completion(&outbox, verifier, |_, _, _| {
            None::<(ServicePrincipal, NotifyAccountBalance, u64)>
        });
    assert!(matches!(
        refused,
        Err(WorthQueryInboundVerifierInstallationDenial::AlreadyInstalled)
    ));

    let effect = emit_notice(&home, AtomicNoticeIntent(1234), 1234, &scope);
    let body = route.message(&owners, &effect, 81);
    assert_eq!(receive(&home, &route, &body), Ok(Posture::Performed));
    assert_eq!(owners.handlers.load(Ordering::SeqCst), 2);
    close(home, &execution);
}

#[test]
fn expired_atomic_callback_principal_can_retry_after_renewal() {
    let owners = Owners::new();
    let lease = checkpoint_capture::lease(128 << 20);
    let execution = worth_execution::ExecutionRequest::leased(&lease);
    let clock =
        WorthQueryAdmissionClock::from_sampler(Arc::new(TimeSampler::new(owners.now.clone())));
    let (home, rail) =
        owners.open_with_admission_clock(execution, true, &[Outcome::Acknowledged], clock.clone());
    let scope =
        WorthQueryRequestScope::new(None, WorthQueryCancellationSource::new().token(), clock);
    let schema = home.runtime().installed_schema();
    let authenticate = || {
        identity::inspection_authentication::authenticate_with_lifetime(
            schema,
            &scope,
            Duration::from_secs(1),
        )
    };
    let original = authenticate();
    let service = Arc::new(Mutex::new(original.clone()));
    let route = install_mapped_atomic_route(
        &home,
        Arc::new(PinnedVerifier::new("atomic-callback-audience")),
        43,
        {
            let service = service.clone();
            move |_, claims, _| Some((service.lock().unwrap().clone(), signed_balance(claims)?))
        },
    );
    let effect = emit_notice(&home, AtomicNoticeIntent(1234), 1234, &scope);
    let body = route.message(&owners, &effect, 84);
    let original_head = home.committed_basis_version();
    owners.now.advance(Duration::from_secs(2));
    assert!(original.is_expired());

    let receive = || {
        home.inbound()
            .receive(&route.handle, &body, &scope)
            .execute()
            .unwrap()
    };
    let pending = receive();
    assert_eq!(pending.posture(), Posture::AcceptedPending);
    assert!(pending.rejection().is_none());
    assert!(!home.committed_basis_version().changed_since(original_head));
    assert_eq!(owners.handlers.load(Ordering::SeqCst), 1);
    assert_eq!(rail.contacts().len(), 1);

    *service.lock().unwrap() = authenticate();
    assert_eq!(receive().posture(), Posture::Performed);
    assert_eq!(receive().posture(), Posture::AlreadyCompleted);
    assert_eq!(owners.handlers.load(Ordering::SeqCst), 2);
    close(home, &execution);
}

mod completion_dst;
mod rejection;

type Claims = worth_query_host::facade::primary_graph::WorthQueryInboundOccurrenceClaims;
type ServicePrincipal = WorthQueryAuthenticatedExternalPrincipal<DispatchHomeSchema>;

fn signed_balance(claims: &Claims) -> Option<u64> {
    Some(u64::from_be_bytes(
        claims.payload.as_slice().try_into().ok()?,
    ))
}

fn install_atomic_route(
    home: &Home,
    verifier: Arc<PinnedVerifier>,
    key: u64,
    balance: fn(&Claims) -> Option<u64>,
) -> Route {
    install_mapped_atomic_route(home, verifier, key, move |schema, claims, scope| {
        let balance = balance(claims)?;
        let service = identity::inspection_authentication::authenticate(schema, scope);
        Some((service, balance))
    })
}

fn install_mapped_atomic_route(
    home: &Home,
    verifier: Arc<PinnedVerifier>,
    key: u64,
    map: impl Fn(
            &worth_query_host::facade::domain::WorthQueryInstalledApplicationSchema<
                DispatchHomeSchema,
            >,
            &Claims,
            &WorthQueryRequestScope,
        ) -> Option<(ServicePrincipal, u64)>
        + Send
        + Sync
        + 'static,
) -> Route {
    let outbox = home
        .runtime()
        .installed_schema()
        .installed_operation(AtomicNotice::reference())
        .unwrap();
    let handle = home
        .inbound()
        .install_with_completion(&outbox, verifier.clone(), move |schema, claims, scope| {
            let (principal, balance) = map(schema, claims, scope)?;
            Some((principal, NotifyAccountBalance { balance }, key))
        })
        .unwrap();
    Route { handle, verifier }
}
