use std::num::NonZeroUsize;
use std::time::Duration;

use worth_query_host::facade::{
    branches::{BranchAbility, BranchDenial},
    forks::{BranchLease, ForkDenial, ForkSpec, OutboundPosture},
    storage::LeaseState,
};

use super::forked_home::on_each_medium;

#[test]
fn fork_listing_readmits_branch_read_and_omits_elapsed_leases() {
    on_each_medium("fork-listing", |world| {
        let admin = world.session("admin");
        let base = admin.branches().disclose_head(admin.branch()).unwrap();
        let parent = world
            .fork(
                "admin",
                ForkSpec::sandbox("parent").lease(BranchLease::hours(1)),
            )
            .unwrap();
        let principal = world.principal("admin");
        let scope = world.scope();
        let inside = parent.session(&principal, &scope).unwrap();
        let limit = NonZeroUsize::new(1).unwrap();
        assert!(matches!(
            inside.branches().list_environment_forks(None, limit),
            Err(ForkDenial::Origin(BranchDenial::ForkConfined))
        ));
        let child = inside
            .branches()
            .fork_environment(ForkSpec::sandbox("sub-fork").outbound(OutboundPosture::Blocked))
            .unwrap();
        let parent_domain = parent.incarnation_domain();
        let child_domain = child.incarnation_domain();
        drop(child);
        drop(inside);
        drop(parent);
        drop(admin);

        let world = world.reopened();
        let admin = world.session("admin");
        let branches = admin.branches();
        let page = branches.list_environment_forks(None, limit).unwrap();
        let [parent] = page.forks() else {
            panic!("one fork fits the first page")
        };
        assert_eq!(parent.name(), "parent");
        assert_eq!(parent.incarnation_domain(), parent_domain);
        assert_eq!(parent.base(), base);
        assert_eq!(parent.lease_state(), LeaseState::Active);
        assert_eq!(
            parent.lease_ends_unix_nanos(),
            Some(1_800_003_600_000_000_000)
        );
        assert_eq!(parent.outbound_posture(), OutboundPosture::Captured);
        assert_eq!(page.next_after(), Some("parent"));
        assert!(matches!(
            world
                .session("bob")
                .branches()
                .list_environment_forks(page.next_after(), limit),
            Err(ForkDenial::Origin(BranchDenial::AbilityDenied(
                BranchAbility::ReadBranches
            )))
        ));
        let next = branches
            .list_environment_forks(page.next_after(), limit)
            .unwrap();
        let [child] = next.forks() else {
            panic!("one fork remains")
        };
        assert_eq!(child.name(), "sub-fork");
        assert_eq!(child.incarnation_domain(), child_domain);
        assert_eq!(child.parent_fork_ordinal(), Some(parent.ordinal()));
        assert_eq!(child.outbound_posture(), OutboundPosture::Blocked);
        assert_eq!(child.lease_ends_unix_nanos(), None);
        assert_eq!(next.next_after(), None);

        world.time.advance(Duration::from_secs(3_600));
        // The child still holds the parent's root at the exact expiry instant.
        assert_eq!(branches.list_environment_forks(None, limit).unwrap(), next);
        assert_eq!(branches.maintain_forks().unwrap().draining, 1);
        let child = branches
            .open_fork::<worth_query_host::facade::forks::Sandboxed>("sub-fork")
            .unwrap();
        child
            .discard(&world.auth("admin"))
            .map_err(|(_, denial)| denial)
            .unwrap();
        branches.maintain_forks().unwrap();
        assert!(branches
            .list_environment_forks(None, limit)
            .unwrap()
            .forks()
            .is_empty());
        drop(admin);
        let reopened = world.reopened();
        assert!(reopened
            .session("admin")
            .branches()
            .list_environment_forks(None, limit)
            .unwrap()
            .forks()
            .is_empty());
    });
}

#[test]
fn checkpoint_reopen_keeps_live_forks_after_retired_names_are_reused() {
    on_each_medium("fork-checkpoint-after-churn", |world| {
        for _ in 0..12 {
            world
                .fork("admin", ForkSpec::sandbox("reused"))
                .unwrap()
                .discard(&world.auth("admin"))
                .map_err(|(_, denial)| denial)
                .unwrap();
        }
        let active = world.fork("admin", ForkSpec::sandbox("reused")).unwrap();
        let domain = active.incarnation_domain();
        drop(active);

        let world = world.reopened();
        let session = world.session("admin");
        let branches = session.branches();
        let page = branches
            .list_environment_forks(None, NonZeroUsize::new(8).unwrap())
            .unwrap();
        let [active] = page.forks() else {
            panic!("only the surviving incarnation is listed");
        };
        assert_eq!(active.name(), "reused");
        assert_eq!(active.incarnation_domain(), domain);
    });
}
