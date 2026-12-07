//! Which effects reach the provider while a fork runs.
use super::*;
use worth_query_host::facade::forks::Live;
use worth_query_host::facade::primary_graph::{
    ExternalEffectCorrelationIdentity, WorthQueryExternalEffectDispatch,
};

#[test]
fn a_capturing_sandbox_keeps_its_effects_and_sends_none() {
    on_each_medium(|world| {
        let (production, _) = world.notify(&world.session(), 1, 8);
        let fork = world.sandbox("capture", OutboundPosture::Captured);
        assert_eq!(world.spy.contacts(), [production], "forking sends nothing");

        let (first, refused) = world.notify_in(&fork, 2, 9);
        assert_eq!(refused.as_deref(), Some("EnvironmentIsolated(Capture)"));
        let (second, _) = world.notify_in(&fork, 3, 10);
        assert_eq!(world.spy.contacts(), [production], "the fork sends nothing");
        let (captured, quarantined) = world.kept(&fork);
        assert_eq!(
            captured,
            [
                (first, 9_u64.to_be_bytes().to_vec()),
                (second, 10_u64.to_be_bytes().to_vec())
            ]
        );
        assert_eq!(quarantined, [production], "the inherited effect stays put");

        let (after, refused) = world.notify(&world.session(), 4, 11);
        assert_eq!(refused, None);
        assert_eq!(world.spy.contacts(), [production, after], "the Home sends");
    });
}

#[test]
fn a_blocking_sandbox_refuses_to_send() {
    on_each_medium(|world| {
        let fork = world.sandbox("block", OutboundPosture::Blocked);
        let (_, refused) = world.notify_in(&fork, 1, 9);
        assert_eq!(refused.as_deref(), Some("EnvironmentIsolated(Block)"));
        assert_eq!(world.spy.contacts(), <[[u8; 32]; 0]>::default());
    });
}

#[test]
fn an_override_sends_only_what_the_fork_itself_committed() {
    on_each_medium(|world| {
        let (inherited, _) = world.notify(&world.session(), 1, 8);
        let fork = world.sandbox("override", OutboundPosture::LiveOutboundOverride);
        let (own, refused) = world.notify_in(&fork, 2, 9);
        assert_eq!(refused, None);
        assert_eq!(world.spy.contacts(), [inherited, own]);
        assert_eq!(world.kept(&fork).1, [inherited]);
    });
}

#[test]
fn a_quarantined_retry_keeps_the_homes_pending_dispatch_provenance() {
    use dispatch::inbound_action::InboundNoticeIntent;
    before_any_provider(|world| {
        let attempt =
            |session: &DispatchSession<'_>| {
                let scope = pending_support::scope().1;
                session.request(&scope).advanced()
                .mutate(InboundNoticeIntent(8))
                .without_source().idempotency(&1)
                .execute_in_program(world.home.runtime(),
                    worth_query_host::facade::runtime::ExecutionAllocationPolicy::SystemAllocation)
            };
        let committed = attempt(&world.session()).expect("production commits with no rail");
        let receipt = committed.receipt().expect("the original receipt");
        let record = receipt
            .dispatch_outbox()
            .expect("the original outbound row");
        let pending = *record.correlation().bytes();
        assert!(
            record.inbound().is_some(),
            "dispatch requires retained receipt provenance"
        );
        world.attach_provider();
        let fork = world.sandbox("inherits", OutboundPosture::LiveOutboundOverride);
        let principal = world.principal();
        let session = fork
            .session(&principal, &pending_support::scope().1)
            .unwrap();
        assert!(
            attempt(&session).is_err(),
            "the fork cannot retry the original key"
        );
        assert!(world.spy.contacts().is_empty());
        assert_eq!(world.kept(&fork).1, [pending]);

        let scope = pending_support::scope().1;
        world
            .home
            .primary_graph()
            .with_application_advancement(&scope, |phase| {
                let graph = world.home.primary_graph();
                let original = graph
                    .observe_committed_dispatch_outbox_by_correlation(&phase, record.correlation())
                    .expect("production still holds the original");
                assert_eq!(original.commit_reference(), receipt.commit_reference());
                let acting = worth_query_execution::facade::application_home_integration::home_branch_observation(
                    graph, session.branch(),
                ).unwrap();
                let fork_branch = acting.basis().relational_basis().identity().branch_id();
                use worth_foundational::facade::OutboundDecision;
                use worth_query_host::facade::primary_graph::WorthQueryExternalDispatchPreparationDenial;
                assert!(matches!(
                    graph.require_environment_dispatch_for_test(fork_branch, &original, &phase, &scope),
                    Err(WorthQueryExternalDispatchPreparationDenial::EnvironmentIsolated(OutboundDecision::Quarantine))
                ));
                let execution = phase.checked_execution_request_for(graph.product_runtime()).unwrap();
                assert!(graph
                    .perform_committed_external_dispatch_for_test(
                        &execution,
                        &phase,
                        world.spy.as_ref(),
                        original,
                        &scope,
                    )
                    .expect("production can still spend its reserved provenance")
                    .is_external_completion());
            })
            .unwrap();
        assert_eq!(world.spy.contacts(), [pending]);
    });
}

#[test]
fn a_retry_refused_after_revocation_keeps_the_forks_pending_dispatch() {
    use dispatch::{inbound_action::InboundNoticeIntent, notify::BalanceNoticeEffect};
    use worth_foundational::facade::OutboundDecision;
    use worth_query_host::facade::primary_graph::WorthQueryExternalDispatchPreparationDenial;

    struct AwaitingReply(Arc<ProviderSpy>);
    impl WorthQueryExternalEffectTransport for AwaitingReply {
        fn dispatch(&self, request: WorthQueryExternalDispatchRequest<'_>) -> Outcome {
            self.0.dispatch(request);
            Outcome::Acknowledged
        }
    }

    before_any_provider(|world| {
        let graph = world.home.primary_graph();
        graph
            .install_external_effect_transport(Arc::new(AwaitingReply(world.spy.clone())))
            .expect("the rail attaches once");
        let fork = world
            .session()
            .branches()
            .fork_environment(
                ForkSpec::scoped_live("pending").admit(BalanceNoticeEffect::reference()),
            )
            .expect("the seeded balance grants the ability");
        let (_, scope) = pending_support::scope();
        let principal = world.principal();
        let session = fork.session(&principal, &scope).unwrap();
        let outcome = session
            .request(&scope)
            .advanced()
            .mutate(InboundNoticeIntent(8))
            .without_source()
            .idempotency(&1)
            .execute_in_program(
                world.home.runtime(),
                worth_query_host::facade::runtime::ExecutionAllocationPolicy::SystemAllocation,
            )
            .expect("the fork commits the inbound-capable effect");
        let receipt = outcome.receipt().expect("the committed receipt");
        let record = receipt.dispatch_outbox().expect("the co-committed outbox");
        let correlation = *record.correlation();
        assert_eq!(world.spy.contacts(), [*correlation.bytes()]);

        let (production, refused) = world.audit(&world.session(), 2, 8);
        assert_eq!(refused, None, "production commits the revocation");
        graph
            .with_application_advancement(&scope, |phase| {
                let original = graph
                    .observe_committed_dispatch_outbox_by_correlation(&phase, &correlation)
                    .expect("the first contact still awaits a response");
                let acting = &original.commit_reference().branch_id;
                assert!(matches!(
                    graph.require_environment_dispatch_for_test(acting, &original, &phase, &scope),
                    Err(
                        WorthQueryExternalDispatchPreparationDenial::EnvironmentIsolated(
                            OutboundDecision::EffectQuarantinedByForkPolicy
                        )
                    )
                ));
            })
            .unwrap();
        assert_eq!(world.spy.contacts(), [*correlation.bytes(), production]);
        drop(session);

        let (_, refusal) = fork
            .discard(&world.auth())
            .expect_err("the send still awaits settlement");
        assert!(matches!(
            refusal,
            ForkDenial::UnsettledBranchEffects(tokens) if tokens == [*correlation.bytes()]
        ));
    });
}

fn reopen_with_unsent_scoped_effect() -> (
    World,
    ExternalEffectCorrelationIdentity,
    worth_foundational::facade::HomeIncarnationDomain,
) {
    use dispatch::notify::BalanceNoticeEffect;

    let path = dispatch::location();
    let handlers = Arc::default();
    let world = World {
        home: open_home(Some(&path), true, &handlers),
        spy: Arc::default(),
        handlers: Arc::clone(&handlers),
        path: Some(path.clone()),
    };
    let fork = world
        .session()
        .branches()
        .fork_environment(ForkSpec::scoped_live("retry").admit(BalanceNoticeEffect::reference()))
        .expect("the forker holds the class grant");
    let domain = fork.incarnation_domain();
    let correlation = emit_inbound_notice(&world, &fork, 1);
    drop(fork);
    drop(world);
    (
        World::open(Some(path), false, handlers),
        correlation,
        domain,
    )
}

#[test]
fn a_reopened_home_can_send_a_scoped_original_before_opening_the_fork() {
    let (world, correlation, domain) = reopen_with_unsent_scoped_effect();
    assert!(contact(&world, &correlation, world.spy.as_ref())
        .unwrap()
        .is_external_completion());
    assert_eq!(world.spy.contacts(), [*correlation.bytes()]);
    assert_eq!(world.spy.origins(), [Some(domain)]);
}

pub(super) fn contact(
    world: &World,
    correlation: &ExternalEffectCorrelationIdentity,
    transport: &dyn WorthQueryExternalEffectTransport,
) -> Result<
    WorthQueryExternalEffectDispatch,
    worth_query_host::facade::primary_graph::WorthQueryExternalDispatchPreparationDenial,
> {
    let (_, scope) = pending_support::scope();
    let graph = world.home.primary_graph();
    graph
        .with_application_advancement(&scope, |phase| {
            let original = graph
                .observe_committed_dispatch_outbox_by_correlation(&phase, correlation)
                .expect("the fork's original outbox survived");
            let execution = phase
                .checked_execution_request_for(graph.product_runtime())
                .unwrap();
            graph.perform_committed_external_dispatch_for_test(
                &execution, &phase, transport, original, &scope,
            )
        })
        .unwrap()
}

#[test]
fn a_draining_fork_cannot_start_contact_for_an_unreserved_effect() {
    use worth_foundational::facade::OutboundDecision;
    use worth_query_host::facade::{
        forks::Live, primary_graph::WorthQueryExternalDispatchPreparationDenial,
    };

    let (world, correlation, _) = reopen_with_unsent_scoped_effect();
    let live = world.session();
    let branches = live.branches();
    let fork = branches.open_fork::<Live>("retry").unwrap();
    let reader = branches.open_fork::<Live>("retry").unwrap();
    let scope = pending_support::scope().1;
    let principal = world.principal();
    let held = reader.session(&principal, &scope).unwrap();

    fork.discard(&world.auth())
        .expect("the lease starts draining");
    assert!(matches!(
        contact(&world, &correlation, world.spy.as_ref()),
        Err(
            WorthQueryExternalDispatchPreparationDenial::EnvironmentIsolated(
                OutboundDecision::EffectQuarantinedByForkPolicy
            )
        )
    ));
    assert!(world.spy.contacts().is_empty());
    drop(held);
}

#[test]
fn one_key_used_in_a_fork_and_its_home_is_two_commits() {
    on_each_medium(|world| {
        let fork = world.sandbox("keys", OutboundPosture::LiveOutboundOverride);
        let (in_fork, _) = world.notify_in(&fork, 7, 9);
        let (in_home, refused) = world.notify(&world.session(), 7, 9);
        assert_eq!(refused, None);
        assert_ne!(in_fork, in_home);
        assert_eq!(world.spy.contacts(), [in_fork, in_home]);
    });
}

#[test]
fn a_live_fork_sends_what_it_commits_and_no_sandbox_forks_into_one() {
    on_each_medium(|world| {
        let live = world
            .session()
            .branches()
            .fork_environment(ForkSpec::live("live"))
            .expect("the owner may send a fork's effects");
        let principal = world.principal();
        let session = live
            .session(&principal, &pending_support::scope().1)
            .expect("a live fork admits its creator");
        let (own, refused) = world.notify(&session, 1, 9);
        assert_eq!(refused, None);
        assert_eq!(world.spy.contacts(), [own]);

        let sandbox = world.sandbox("contained", OutboundPosture::Captured);
        let inside = sandbox
            .session(&principal, &pending_support::scope().1)
            .expect("a sandbox admits its creator");
        let widened = inside
            .branches()
            .fork_environment(ForkSpec::live("escape"))
            .err();
        assert!(matches!(widened, Some(ForkDenial::Catalog(_))));
        let nested = inside
            .branches()
            .fork_environment(ForkSpec::sandbox("nested"))
            .expect("a sandbox forks a sandbox");
        let (_, refused) = world.notify_in(&nested, 2, 10);
        assert_eq!(refused.as_deref(), Some("EnvironmentIsolated(Capture)"));
        assert_eq!(world.spy.contacts(), [own]);
        assert!(matches!(
            world
                .session()
                .branches()
                .open_fork::<Live>("contained")
                .err(),
            Some(ForkDenial::PostureMismatch)
        ));
    });
}

#[test]
fn restoring_a_grant_allows_contact_without_reopening_the_home() {
    use dispatch::notify::BalanceNoticeEffect;

    on_each_medium(|world| {
        let live = world.session();
        let fork = live
            .branches()
            .fork_environment(
                ForkSpec::scoped_live("restore").admit(BalanceNoticeEffect::reference()),
            )
            .unwrap();
        let (revocation, refused) = world.audit(&live, 1, 8);
        assert_eq!(refused, None);
        let correlation = emit_inbound_notice(&world, &fork, 2);
        assert_eq!(world.spy.contacts(), [revocation]);

        let (restoration, refused) = world.audit(&live, 3, 7);
        assert_eq!(refused, None);
        contact(&world, &correlation, world.spy.as_ref())
            .expect("the live Home can reserve the original again");
        assert_eq!(
            world.spy.contacts(),
            [revocation, restoration, *correlation.bytes()]
        );
        assert_eq!(
            world.spy.origins(),
            [None, None, Some(fork.incarnation_domain())]
        );
    });
}
