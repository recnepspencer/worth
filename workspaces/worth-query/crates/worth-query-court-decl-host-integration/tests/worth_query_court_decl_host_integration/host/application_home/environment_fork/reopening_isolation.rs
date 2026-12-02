//! Which effects reach the provider after the Home opens again.
use super::*;

/// A sandbox with one captured effect over one production effect, reopened.
fn isolation_survives(closed: bool) {
    on_each_medium(|world| {
        let (production, _) = world.notify(&world.session(), 1, 8);
        let fork = world.sandbox("kept", OutboundPosture::Captured);
        let (captured, _) = world.notify_in(&fork, 2, 9);
        let before = world.kept(&fork);
        assert_eq!(world.spy.contacts(), [production]);
        drop(fork);

        let durable = world.path.is_some();
        let world = world.reopened(closed);
        let sent = || match durable {
            true => Vec::new(),
            false => vec![production],
        };
        assert_eq!(world.spy.contacts(), sent(), "opening sends nothing");
        // Asked before anyone opens the fork by name: the branch decides.
        let fork: Sandbox = world
            .session()
            .branches()
            .open_fork("kept")
            .expect("a sandbox reopens as a sandbox");
        assert_eq!(world.kept(&fork), before, "what it kept is what it kept");
        let (later, refused) = world.notify_in(&fork, 3, 10);
        assert_eq!(refused.as_deref(), Some("EnvironmentIsolated(Capture)"));
        assert_eq!(world.spy.contacts(), sent(), "and it still sends nothing");
        let (kept, quarantined) = world.kept(&fork);
        let kept: Vec<_> = kept.into_iter().map(|effect| effect.0).collect();
        assert_eq!(kept, [captured, later]);
        assert_eq!(quarantined, [production]);
    });
}

#[test]
fn a_sandbox_sends_nothing_after_its_home_closes_and_opens() {
    isolation_survives(true);
}

#[test]
fn a_sandbox_sends_nothing_after_its_home_is_lost_and_opens() {
    isolation_survives(false);
}

#[test]
fn a_discarded_sandbox_takes_its_effects_with_it() {
    on_each_medium(|world| {
        let fork = world.sandbox("gone", OutboundPosture::Captured);
        world.notify_in(&fork, 1, 9);
        fork.discard(&world.auth())
            .map_err(|(_, denial)| denial)
            .expect("its creator discards it");
        let world = world.reopened(true);
        assert!(matches!(
            world
                .session()
                .branches()
                .open_fork::<Sandboxed>("gone")
                .err(),
            Some(ForkDenial::NotFound)
        ));
        assert_eq!(world.spy.contacts(), <[[u8; 32]; 0]>::default());
        let (after, refused) = world.notify(&world.session(), 2, 8);
        assert_eq!((refused, world.spy.contacts()), (None, vec![after]));
    });
}

#[test]
fn close_names_the_live_fork_and_returns_the_home_until_the_handle_is_released() {
    use worth_query_host::facade::primary_graph::WorthQueryHomeRetirementOwner;

    on_each_medium(|world| {
        let fork = world.sandbox("close-custody", OutboundPosture::Captured);
        let volatile_auth = world.path.is_none().then(|| world.auth());
        let lease = checkpoint_capture::lease(128 * 1024 * 1024);
        let request = worth_execution::ExecutionRequest::leased(&lease);
        let refused = match world.home.close(&request) {
            Ok(_) => panic!("the fork holds the runtime"),
            Err(refused) => refused,
        };
        assert_eq!(
            refused.retained_branch_holder(),
            Some(WorthQueryHomeRetirementOwner::EnvironmentFork),
            "{refused:?}",
        );
        let home = refused.resume().expect("the original Home can resume");
        if let Some(auth) = volatile_auth {
            fork.discard(&auth)
                .map_err(|(_, denial)| denial)
                .expect("the Memory fork settles before close");
        } else {
            drop(fork);
        }
        home.close(&request)
            .expect("the fork handle was released")
            .reclaim();

        if let Some(path) = world.path {
            let world = World::open(Some(path), false, world.handlers);
            let reopened = world
                .session()
                .branches()
                .open_fork::<Sandboxed>("close-custody")
                .expect("close keeps the durable fork lease");
            assert_eq!(reopened.name(), "close-custody");
        }
    });
}
