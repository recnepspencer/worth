//! Who may make a scoped fork send a class, asked when the fork is created and
//! again at every contact. The audit grant covers the account only while it
//! holds its seeded balance, so a production commit revokes it alone.
use super::*;
use dispatch::audit::AuditNoticeEffect;
use worth_query_host::facade::forks::Live;

fn auditing(world: &World, name: &str) -> Result<Fork<DispatchHomeProgram, Live>, ForkDenial> {
    world
        .session()
        .branches()
        .fork_environment(ForkSpec::scoped_live(name).admit(AuditNoticeEffect::reference()))
}

#[test]
fn creating_a_scoped_fork_needs_the_forkers_ability_for_each_admitted_class() {
    on_each_medium(|world| {
        let granted = auditing(&world, "granted").expect("the seeded balance grants audits");
        drop(granted);
        let (_, refused) = world.notify(&world.session(), 1, 8);
        assert_eq!(refused, None, "production moves the balance");
        let class = AuditNoticeEffect::reference().name();
        assert!(matches!(
            auditing(&world, "revoked").err(),
            Some(ForkDenial::EffectAbilityDenied(denied)) if denied == class
        ));
        let session = world.session();
        let branches = session.branches();
        assert!(
            matches!(
                branches.open_fork::<Live>("revoked").err(),
                Some(ForkDenial::NotFound)
            ),
            "a refused fork is never recorded"
        );
    });
}

#[test]
fn a_forker_revoked_after_creation_sends_nothing_more() {
    on_each_medium(|world| {
        let fork = auditing(&world, "audit").expect("the seeded balance grants audits");
        let principal = world.principal();
        let scope = pending_support::scope().1;
        let session = fork
            .session(&principal, &scope)
            .expect("its creator acts in it");
        let (sent, refused) = world.audit(&session, 1, 9);
        assert_eq!(refused, None, "the forker holds the audit grant");
        assert_eq!(world.spy.contacts(), [sent]);

        let (production, refused) = world.notify(&world.session(), 2, 8);
        assert_eq!(
            refused, None,
            "production moves the balance and revokes the grant"
        );
        let (_, refused) = world.audit(&session, 3, 10);
        assert_eq!(
            refused.as_deref(),
            Some("EnvironmentIsolated(EffectQuarantinedByForkPolicy)"),
            "the contact asks again and the revoked forker sends nothing"
        );
        assert_eq!(world.spy.contacts(), [sent, production]);
    });
}

#[test]
fn an_advanced_home_uses_its_installed_scoped_authorization() {
    use worth_query_host::facade::WorthQueryHomeConfig;

    let build = ApplicationBuildIdentity::parse(env!("WORTH_IMPLEMENTATION_BUILD_ID")).unwrap();
    for install_default in [false, true] {
        let config = WorthQueryHomeConfig::new(build, (Arc::default(),))
            .with_initial_state_rows(3)
            .with_initial_state(|_, graph, schema| dispatch::schema::seed(graph, schema));
        let config = if install_default {
            config.with_program_fork_authorization()
        } else {
            config
        };
        let home = DispatchHome::open_memory(config).expect("the advanced Home opens");
        let world = World {
            home,
            spy: Arc::default(),
            handlers: Arc::default(),
            path: None,
        };
        let result = auditing(&world, "configured");
        if install_default {
            assert!(
                result.is_ok(),
                "the installed program grant admits the fork"
            );
        } else {
            assert!(matches!(
                result.err(),
                Some(ForkDenial::EffectAbilityNotDeclared(class))
                    if class == AuditNoticeEffect::reference().name()
            ));
        }
    }
}
