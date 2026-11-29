//! Installed resolution of an unowned kind across generator owners.

use super::*;

#[test]
fn ambiguous_resolve_on_an_unowned_entity_kind_reports_empty_owners() {
    *HELD_BADGE.lock().unwrap() = None;
    *OBSERVED_OWNERS.lock().unwrap() = None;
    let limits =
        host_limits(worth_query_host::facade::admission::authenticated_principal::WorthQueryAdmissionClock::system());
    let host: WorthQueryProgramApplicationRuntime<Schema, Program> = in_memory_program(
        ApplicationProgramAuthoring::<Schema, Program>::begin()
            .validated_program()
            .unwrap(),
        Schema::declaration().unwrap(),
        ((),),
        ApplicationBuildIdentity::parse("91820000-0000-0000-0000-00000000b71e").unwrap(),
        limits,
        |_, graph, installed| {
            graph.bind_principal(
                &installed.principal_binding(Actor::reference()).unwrap(),
                WorthQueryApplicationPrincipalKey::new("operator").unwrap(),
                1,
                operator_identity(),
                WorthQueryPrincipalMappingStatus::Enabled,
            )?;
            for key in ["anchor", "base"] {
                let seed = WorthQueryApplicationEntitySeed::new(
                    entity(Storage, Badge),
                    WorthQueryApplicationEntityKey::new(key).unwrap(),
                )
                .field(BadgeFactsRow::select_badgekey(), key.to_owned())
                .field(BadgeFactsRow::select_badgevalue(), 0)
                .persistent_name("authored");
                graph.bind_entity(seed)?;
            }
            Ok(())
        },
    )
    .expect("unowned badge world installs");
    let scope = request_scope();
    let principal = authenticate_operator(host.installed_schema(), &scope);
    let branch = host.current_world();
    for (scope_key, phase, key) in [("base", 0, "unowned-split"), ("anchor", 1, "unowned-probe")] {
        let out = host
            .request(&principal, &scope)
            .on_branch(branch)
            .advanced()
            .mutate(SplitIntent {
                scope: scope_key.into(),
                phase,
            })
            .without_source()
            .idempotency(&key.to_owned())
            .execute_in_program(&host, ExecutionAllocationPolicy::SystemAllocation)
            .unwrap();
        if phase == 0 {
            assert!(
                matches!(out, WorthQueryApplicationMutationOutcome::Committed { .. }),
                "{out:?}"
            );
        } else {
            assert!(
                matches!(out, WorthQueryApplicationMutationOutcome::DomainDenied(_)),
                "{out:?}"
            );
        }
    }
    let candidates = OBSERVED_OWNERS
        .lock()
        .unwrap()
        .take()
        .expect("phase 1 observed ambiguous split");
    assert_eq!(candidates.len(), 2, "{candidates:?}");
    for (name, owner_count) in &candidates {
        assert_eq!(
            *owner_count, 0,
            "Unowned candidate {name:?} must report 0 owners"
        );
    }
}
