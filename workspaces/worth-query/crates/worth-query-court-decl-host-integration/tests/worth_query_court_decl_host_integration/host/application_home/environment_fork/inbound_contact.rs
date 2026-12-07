//! A scoped inbound-capable effect gains lasting custody only when contact can have reached its provider.
use super::*;
use dispatch::notify::BalanceNoticeEffect;
use worth_foundational::facade::OutboundDecision;
use worth_query_host::facade::{
    admission::authenticated_principal::WorthQueryAdmissionClock,
    forks::Live,
    primary_graph::{
        WorthQueryExternalDispatchPreparationDenial as Denial, WorthQueryRuntimeClock,
    },
    runtime::time::{system_time_sampler, ControlledTime},
};

fn fork(world: &World) -> Fork<DispatchHomeProgram, Live> {
    world
        .session()
        .branches()
        .fork_environment(ForkSpec::scoped_live("inbound").admit(BalanceNoticeEffect::reference()))
        .unwrap()
}

#[test]
fn an_uncontacted_effect_with_no_transport_does_not_hold_its_fork() {
    before_any_provider(|world| {
        let fork = fork(&world);
        emit_inbound_notice(&world, &fork, 1);
        fork.discard(&world.auth())
            .expect("no provider could have seen the effect");
        assert!(world.spy.contacts().is_empty());
    });
}

#[test]
fn a_pre_reserved_effect_cannot_start_contact_on_a_draining_fork() {
    on_each_medium(|world| {
        let fork = fork(&world);
        let reader = world
            .session()
            .branches()
            .open_fork::<Live>("inbound")
            .unwrap();
        let scope = pending_support::scope().1;
        let principal = world.principal();
        let held = reader.session(&principal, &scope).unwrap();
        fork.discard(&world.auth())
            .expect("the existing loan starts draining");

        let (_, denial) = commit_inbound_notice(&world, &held, 1);
        assert_eq!(
            denial,
            Some(Denial::EnvironmentIsolated(
                OutboundDecision::EffectQuarantinedByForkPolicy,
            ))
        );
        assert!(world.spy.contacts().is_empty());
        drop(held);
    });
}

#[test]
fn a_failed_first_attempt_gives_back_its_scoped_custody() {
    for path in [None, Some(dispatch::location())] {
        let time = system_time_sampler().wall().unwrap().unix_nanos();
        let clock = Arc::new(ControlledTime::at_unix_nanos(time));
        let location = path.clone().map_or(
            WorthQueryApplicationHomeLocation::MemoryOnly,
            WorthQueryApplicationHomeLocation::Directory,
        );
        let handlers: Arc<AtomicUsize> = Arc::default();
        let request = dispatch::request_at_location(
            location,
            ApplicationBuildIdentity::parse(env!("WORTH_IMPLEMENTATION_BUILD_ID")).unwrap(),
            handlers.clone(),
            true,
        )
        .with_authorization_time_source(
            WorthQueryRuntimeClock::from(clock.clone())
                .with_admission_clock(WorthQueryAdmissionClock::system()),
        );
        let lease = checkpoint_capture::lease(128 << 20);
        let home = with_bootstrap_advancement_from_request(
            worth_execution::ExecutionRequest::leased(&lease),
            |phase| request.open_in_advancement(&phase),
        )
        .unwrap()
        .unwrap();
        let world = World {
            home,
            spy: Arc::default(),
            handlers,
            path,
        };
        let fork = fork(&world);
        let correlation = emit_inbound_notice(&world, &fork, 1);
        clock.set_wall_available(false);
        let outcome = isolation::contact(&world, &correlation, world.spy.as_ref());
        clock.set_wall_available(true);
        assert!(
            matches!(outcome, Err(Denial::TimeObservationDenied)),
            "{outcome:?}"
        );
        assert!(world.spy.contacts().is_empty());
        fork.discard(&world.auth())
            .expect("pre-contact refusal releases the restored reservation");
    }
}
