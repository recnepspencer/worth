//! A source that forbids branching names its own rule on a first keyed
//! fork, as it does on the unkeyed one. Once a creation exists, the same
//! rule reads exactly like lost access.
use super::super::fixture::Cad;
use super::*;
use worth_query_host::{BranchProtection, Home, PrincipalId, RefusalKind};

fn deny(home: &Home<Cad>, who: PrincipalId, right: Ability) {
    let g = home.governance();
    g.grant(&Grant::deny(
        g.grant_id(b"withdraw"),
        who,
        Rights::of(&[right]),
        GrantTarget::Branch(MAIN),
    ))
    .unwrap();
}

#[test]
fn a_first_keyed_fork_refuses_a_forbidding_source_like_the_unkeyed_fork() {
    for withheld in [None, Some(Ability::Fork), Some(Ability::Enter)] {
        let home = ram_home();
        let actor = principal(&home, "planner", OWNER);
        let session = home.session(actor).unwrap();
        let branches = session.branches();
        let expected = session.expected_head().unwrap();
        let governance = home.governance();
        governance
            .protect(MAIN, BranchProtection::open().forbid_branch_from())
            .unwrap();
        if let Some(right) = withheld {
            deny(&home, actor, right);
        }
        let unkeyed = home.fork_environment(&session, "trial").unwrap_err();
        assert_eq!(unkeyed.kind(), RefusalKind::Protection, "{withheld:?}");
        let keyed = branches
            .fork_environment_keyed("trial", KEY, expected)
            .unwrap_err();
        assert_eq!(
            (keyed.spec(), format!("{keyed:?}")),
            (unkeyed.spec(), format!("{unkeyed:?}")),
            "{withheld:?}"
        );
        // Only a submission learns the rule. A lookup never does.
        assert!(matches!(
            branches.created_environment(KEY),
            Err(Error::CreationNoLongerVisible)
        ));
        governance.protect(MAIN, BranchProtection::open()).unwrap();
        if withheld.is_some() {
            assert!(matches!(
                branches.fork_environment_keyed("trial", KEY, expected),
                Err(Error::CreationNoLongerVisible)
            ));
            continue;
        }
        // The refusal left the key free. Protecting the source moved it.
        let current = session.expected_head().unwrap();
        let (id, _) = branches
            .fork_environment_keyed("trial", KEY, current)
            .and_then(Acted::executed)
            .unwrap();
        assert_eq!(branches.created_environment(KEY).unwrap(), id);
    }
}

#[test]
fn forbidding_the_source_after_a_creation_reads_like_lost_access() {
    let mut observations = Vec::new();
    for withheld in [None, Some(Ability::Fork), Some(Ability::Enter)] {
        let home = ram_home();
        let actor = principal(&home, "planner", OWNER);
        let session = home.session(actor).unwrap();
        let branches = session.branches();
        let expected = session.expected_head().unwrap();
        let create = |name| branches.fork_environment_keyed(name, KEY, expected);
        let (id, _) = create("trial").and_then(Acted::executed).unwrap();
        let governance = home.governance();
        match withheld {
            Some(right) => deny(&home, actor, right),
            None => governance
                .protect(MAIN, BranchProtection::open().forbid_branch_from())
                .unwrap(),
        }
        for refusal in [
            branches.created_environment(KEY).unwrap_err(),
            create("trial").unwrap_err(),
            create("changed").unwrap_err(),
        ] {
            assert!(
                matches!(refusal, Error::CreationNoLongerVisible),
                "{withheld:?}: {refusal:?}"
            );
            observations.push((refusal.spec(), format!("{refusal:?}")));
        }
        if withheld.is_none() {
            governance.protect(MAIN, BranchProtection::open()).unwrap();
            assert!(matches!(create("trial"), Ok(Acted::Replayed { .. })));
            assert_eq!(branches.created_environment(KEY).unwrap(), id);
        }
    }
    assert!(observations.iter().all(|seen| seen == &observations[0]));
}
