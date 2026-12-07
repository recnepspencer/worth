//! A transport-only scoped effect stays with its branch until the provider settles it.
use super::*;
use dispatch::audit::{AuditNoticeEffect, NotifyAccountAudit};
use worth_query_host::facade::{forks::Live, runtime::ExecutionAllocationPolicy};

struct RespondingProvider(Arc<ProviderSpy>, Outcome);

impl WorthQueryExternalEffectTransport for RespondingProvider {
    fn dispatch(&self, request: WorthQueryExternalDispatchRequest<'_>) -> Outcome {
        self.0.dispatch(request);
        self.1
    }
}

#[test]
fn a_transport_acknowledgement_keeps_fork_custody_until_completion() {
    before_any_provider(|world| {
        world
            .home
            .primary_graph()
            .install_external_effect_transport(Arc::new(RespondingProvider(
                world.spy.clone(),
                Outcome::Acknowledged,
            )))
            .unwrap();
        let fork = world
            .session()
            .branches()
            .fork_environment(
                ForkSpec::scoped_live("transport").admit(AuditNoticeEffect::reference()),
            )
            .unwrap();
        let principal = world.principal();
        let scope = pending_support::scope().1;
        let session = fork.session(&principal, &scope).unwrap();
        let outcome = session
            .request(&scope)
            .advanced()
            .mutate(NotifyAccountAudit { balance: 7 })
            .without_source()
            .idempotency(&1)
            .execute_in_program(
                world.home.runtime(),
                ExecutionAllocationPolicy::SystemAllocation,
            )
            .unwrap();
        let receipt = outcome.receipt().unwrap();
        assert!(receipt.external_dispatch_preparation_denial().is_none());
        let correlation = *receipt.dispatch_outbox().unwrap().correlation();
        let token = *correlation.bytes();
        assert_eq!(world.spy.contacts(), [token]);
        drop(session);

        let (fork, denial) = fork
            .discard(&world.auth())
            .expect_err("receipt is not settlement");
        assert!(matches!(denial, ForkDenial::UnsettledBranchEffects(tokens) if tokens == [token]));
        let rejected = RespondingProvider(world.spy.clone(), Outcome::Rejected);
        let retry = isolation::contact(&world, &correlation, &rejected).unwrap();
        assert!(retry.posture().proven_no_effect().is_some());
        drop(fork);

        // Directory custody is reconstructed from the committed outbox and attempt journal.
        let world = world.reopened(false);
        let fork = world
            .session()
            .branches()
            .open_fork::<Live>("transport")
            .unwrap();
        let (fork, denial) = fork
            .discard(&world.auth())
            .expect_err("the effect still owns custody");
        assert!(matches!(denial, ForkDenial::UnsettledBranchEffects(tokens) if tokens == [token]));

        assert!(isolation::contact(&world, &correlation, world.spy.as_ref())
            .unwrap()
            .is_external_completion());
        fork.discard(&world.auth())
            .expect("a confirmed completion releases custody");
    });
}
