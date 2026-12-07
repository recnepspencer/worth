//! What a scoped live fork sends: the classes it admits, each tagged with the
//! fork that committed it, and nothing else, however its Home ends and opens.
use super::*;
use dispatch::notify::BalanceNoticeEffect;
use worth_query_host::facade::forks::Live;

type Scoped = Fork<DispatchHomeProgram, Live>;

const HELD: &str = "EnvironmentIsolated(EffectQuarantinedByForkPolicy)";

impl World {
    /// A live fork that admits balance notices and no other class.
    fn scoped(&self, name: &str) -> Scoped {
        self.session()
            .branches()
            .fork_environment(ForkSpec::scoped_live(name).admit(BalanceNoticeEffect::reference()))
            .expect("the account's owner may send balance notices from a fork")
    }

    /// Run `act` in a Session of `fork` as its creator.
    fn in_scoped<T>(&self, fork: &Scoped, act: impl FnOnce(&DispatchSession<'_>) -> T) -> T {
        let principal = self.principal();
        let session = fork
            .session(&principal, &pending_support::scope().1)
            .expect("a scoped fork admits its creator");
        act(&session)
    }
}

#[test]
fn a_scoped_fork_sends_its_admitted_class_tagged_with_itself_and_holds_every_other() {
    on_each_medium(|world| {
        let fork = world.scoped("preview");
        let domain = Some(fork.incarnation_domain());
        let (sent, refused) = world.in_scoped(&fork, |session| world.notify(session, 1, 9));
        assert_eq!(refused, None, "an admitted class reaches its owner");
        let (_, refused) = world.in_scoped(&fork, |session| world.audit(session, 2, 10));
        assert_eq!(refused.as_deref(), Some(HELD), "every other class stays");
        assert_eq!(world.spy.contacts(), [sent]);
        assert_eq!(
            world.spy.origins(),
            [domain],
            "the owner knows which fork sent it"
        );

        let (production, refused) = world.audit(&world.session(), 3, 11);
        assert_eq!(refused, None, "production sends its own audit notices");
        assert_eq!(world.spy.contacts(), [sent, production]);
        assert_eq!(world.spy.origins(), [domain, None]);
    });
}

/// A scoped fork's policy, recorded with it, after its Home ends and opens.
fn scope_survives(closed: bool) {
    on_each_medium(|world| {
        let fork = world.scoped("kept");
        let domain = fork.incarnation_domain();
        let (before, _) = world.in_scoped(&fork, |session| world.notify(session, 1, 9));
        drop(fork);

        let durable = world.path.is_some();
        let world = world.reopened(closed);
        let sent = |later: &[[u8; 32]]| match durable {
            true => later.to_vec(),
            false => [&[before][..], later].concat(),
        };
        assert_eq!(world.spy.contacts(), sent(&[]), "opening sends nothing");
        let session = world.session();
        let page = session
            .branches()
            .list_environment_forks(None, std::num::NonZeroUsize::MIN)
            .unwrap();
        let listed = &page.forks()[0];
        assert_eq!(listed.outbound_posture(), OutboundPosture::Scoped);
        assert_eq!(
            listed.admitted_effects(),
            [BalanceNoticeEffect::reference().name()]
        );
        let json = serde_json::to_value(listed).unwrap();
        assert_eq!(json["outbound_posture"], "Scoped");

        let fork: Scoped = session
            .branches()
            .open_fork("kept")
            .expect("a scoped fork reopens as a live fork");
        assert_eq!(fork.incarnation_domain(), domain);
        let (after, refused) = world.in_scoped(&fork, |session| world.notify(session, 2, 10));
        assert_eq!(refused, None);
        let (_, refused) = world.in_scoped(&fork, |session| world.audit(session, 3, 11));
        assert_eq!(refused.as_deref(), Some(HELD));
        assert_eq!(world.spy.contacts(), sent(&[after]));
        assert_eq!(world.spy.origins().last(), Some(&Some(domain)));
    });
}

#[test]
fn a_scoped_fork_keeps_its_scope_after_its_home_closes_and_opens() {
    scope_survives(true);
}

#[test]
fn a_scoped_fork_keeps_its_scope_after_its_home_is_lost_and_opens() {
    scope_survives(false);
}

#[test]
fn a_scoped_forks_own_forks_send_nothing() {
    on_each_medium(|world| {
        let fork = world.scoped("parent");
        let child = world.in_scoped(&fork, |session| {
            let widened = session
                .branches()
                .fork_environment(
                    ForkSpec::scoped_live("child").admit(BalanceNoticeEffect::reference()),
                )
                .err();
            assert!(
                matches!(widened, Some(ForkDenial::Catalog(_))),
                "{widened:?}"
            );
            session
                .branches()
                .fork_environment(ForkSpec::sandbox("child"))
                .expect("a scoped fork forks a capturing sandbox")
        });
        let (_, refused) = world.notify_in(&child, 1, 9);
        assert_eq!(refused.as_deref(), Some("EnvironmentIsolated(Capture)"));
        assert!(world.spy.contacts().is_empty());
    });
}
