//! Which effects reach the provider while a fork runs.
use super::*;
use worth_query_host::facade::forks::Live;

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
fn an_effect_pending_when_a_fork_is_made_is_never_sent_from_it() {
    before_any_provider(|world| {
        let (pending, _) = world.notify(&world.session(), 1, 8);
        world.attach_provider();
        let fork = world.sandbox("inherits", OutboundPosture::LiveOutboundOverride);
        let principal = world.principal();
        let session = fork
            .session(&principal, &pending_support::scope().1)
            .expect("an open fork admits its creator");
        // Retrying the original request is how a pending effect is sent. The
        // original belongs to the Home, so a fork cannot retry it.
        assert!(world.attempt(&session, 1, 8).is_err());
        assert_eq!(world.spy.contacts(), <[[u8; 32]; 0]>::default());
        assert_eq!(world.kept(&fork).1, [pending]);
        drop(session);
        let (own, refused) = world.notify_in(&fork, 2, 9);
        assert_eq!(refused, None);
        assert_eq!(world.spy.contacts(), [own], "only its own");
    });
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
