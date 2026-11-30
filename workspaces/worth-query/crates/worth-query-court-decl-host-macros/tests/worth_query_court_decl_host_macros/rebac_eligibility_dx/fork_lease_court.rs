//! Leases of nested forks: an ended lease takes nothing from a reader or a
//! child that is still there, and gives everything back once they are gone.
use std::time::Duration;

use worth_query_host::facade::forks::{BranchLease, ForkDenial, ForkMaintenance, ForkSpec, Live};
use worth_query_host::facade::storage::LeaseState;

use super::forked_home::{on_each_medium, ForkedHome, SandboxFork};
use super::*;

const LEASE: BranchLease = BranchLease::hours(1);
const PAST_LEASE: Duration = Duration::from_secs(3_601);

fn child_of(world: &ForkedHome, parent: &SandboxFork, name: &str) -> SandboxFork {
    parent
        .session(&world.principal("admin"), &world.scope())
        .expect("the parent is open")
        .branches()
        .fork_environment(ForkSpec::sandbox(name))
        .expect("a fork forks")
}

fn maintain(world: &ForkedHome) -> ForkMaintenance {
    world
        .session("admin")
        .branches()
        .maintain_forks()
        .expect("maintenance runs")
}

/// The site's documents as the fork's administrator eligibility sees them.
fn reads(session: &Session<'_>) -> bool {
    session.eligibility(&approve("D1")).is_ok()
}

#[test]
fn a_grandchild_and_its_reader_outlive_the_lease_they_were_forked_under() {
    on_each_medium("fork-nested-lease", |world| {
        let parent = world
            .fork("admin", ForkSpec::sandbox("parent").lease(LEASE))
            .expect("a leased fork");
        let child = child_of(&world, &parent, "child");
        let grandchild = child_of(&world, &child, "grandchild");
        let admin = world.principal("admin");
        let reader = grandchild
            .session(&admin, &world.scope())
            .expect("a reader in the grandchild");

        world.time.advance(PAST_LEASE);
        let ended = maintain(&world);
        assert_eq!((ended.leases_ended, ended.released), (1, 0));
        assert_eq!(parent.lease_state(), LeaseState::Expiring);
        assert!(
            matches!(
                parent.session(&admin, &world.scope()).err(),
                Some(ForkDenial::ForkExpired)
            ),
            "an ended lease admits no new session"
        );
        assert!(reads(&reader), "the reader loses nothing");
        assert_eq!(child.lease_state(), LeaseState::Active);

        for fork in [child, grandchild_handle(&world)] {
            fork.discard(&world.auth("admin"))
                .map_err(|(_, denial)| denial)
                .expect("its creator discards it");
        }
        assert!(reads(&reader), "a discarded fork keeps its last reader");
        assert_eq!(maintain(&world).released, 0, "nothing has drained yet");

        drop(reader);
        drop(grandchild);
        assert_eq!(
            maintain(&world).released,
            3,
            "then the whole chain is released"
        );
        assert_eq!(parent.lease_state(), LeaseState::Expired);
        for name in ["parent", "child", "grandchild"] {
            assert!(
                matches!(open(&world, name), Err(ForkDenial::NotFound)),
                "{name} is gone"
            );
        }
        assert_eq!(maintain(&world), ForkMaintenance::default());
    });
}

fn grandchild_handle(world: &ForkedHome) -> SandboxFork {
    open(world, "grandchild").expect("a second handle on the grandchild")
}

fn open(world: &ForkedHome, name: &str) -> Result<SandboxFork, ForkDenial> {
    world.session("admin").branches().open_fork(name)
}

#[test]
fn a_fork_is_the_same_environment_after_reopening() {
    on_each_medium("fork-reopen", |world| {
        let fork = world
            .fork("admin", ForkSpec::sandbox("kept").lease(LEASE))
            .expect("a leased fork");
        let child = child_of(&world, &fork, "kept-child");
        let domain = fork.incarnation_domain();
        drop((fork, child));

        let world = world.reopened();
        let fork = open(&world, "kept").expect("a dropped handle keeps the fork");
        assert_eq!(fork.incarnation_domain(), domain);
        let live = world
            .session("admin")
            .branches()
            .open_fork::<Live>("kept")
            .err();
        assert!(matches!(live, Some(ForkDenial::PostureMismatch)));
        assert!(matches!(
            world
                .session("alice")
                .branches()
                .open_fork::<worth_query_host::facade::forks::Sandboxed>("kept")
                .err(),
            Some(ForkDenial::NotForker)
        ));
        drop(fork);
        world.time.advance(PAST_LEASE);
        assert_eq!(maintain(&world).leases_ended, 1);
        let child = open(&world, "kept-child").expect("the child keeps its own lease");
        child
            .discard(&world.auth("admin"))
            .map_err(|(_, denial)| denial)
            .expect("the child is discarded");
        maintain(&world);
        assert!(matches!(open(&world, "kept"), Err(ForkDenial::NotFound)));
    });
}

#[test]
fn a_released_name_is_free_and_a_held_one_is_not() {
    on_each_medium("fork-names", |world| {
        let first = world
            .fork("admin", ForkSpec::sandbox("again"))
            .expect("a fork");
        let domain = first.incarnation_domain();
        assert!(matches!(
            world.fork("admin", ForkSpec::sandbox("again")).err(),
            Some(ForkDenial::Catalog(_))
        ));
        first
            .discard(&world.auth("admin"))
            .map_err(|(_, denial)| denial)
            .expect("discarded");
        let second = world
            .fork("admin", ForkSpec::sandbox("again"))
            .expect("the name is free");
        assert_ne!(second.incarnation_domain(), domain);
        drop(second);
        drop(world.reopened());
    });
}

#[test]
fn elapsed_leases_fence_all_new_fork_uses_even_when_a_child_holds_the_roots() {
    for with_child in [false, true] {
        on_each_medium("fork-fence", |world| {
            use worth_query_host::facade::forks::{ForkPrincipalPolicy, MigrationPlan};
            let spec = ForkSpec::sandbox("elapsed")
                .lease(LEASE)
                .clock_frozen_at_origin()
                .principals(ForkPrincipalPolicy::ImpersonateInSandbox);
            let fork = world.fork("admin", spec).unwrap();
            let child = with_child.then(|| child_of(&world, &fork, "holder"));
            let reading = fork.clock().now().unwrap();
            let principal = world.principal("admin");
            let scope = world.scope();
            let auth = world.auth("admin");

            world.time.advance(PAST_LEASE);
            assert!(matches!(
                open(&world, "elapsed"),
                Err(ForkDenial::ForkExpired)
            ));
            assert_eq!(
                fork.lease_state(),
                if with_child {
                    LeaseState::Expiring
                } else {
                    LeaseState::Expired
                }
            );
            assert!(matches!(
                world
                    .session("admin")
                    .branches()
                    .open_dry_run::<program::QmsProgram>("elapsed"),
                Err(ForkDenial::ForkExpired)
            ));
            assert!(matches!(
                fork.clock().advance_to(reading + PAST_LEASE, &auth),
                Err(ForkDenial::ForkExpired)
            ));
            assert!(matches!(
                fork.impersonate(&principal, program::identity("alice"), &scope),
                Err(ForkDenial::ForkExpired)
            ));
            assert!(matches!(
                fork.into_dry_run::<program::QmsProgram>(&auth, MigrationPlan::new(16)),
                Err((_, ForkDenial::ForkExpired))
            ));
            drop(child);
        });
    }
}

#[test]
fn a_fork_pin_is_visible_through_the_homes_storage_owner() {
    on_each_medium("fork-frontier-pin", |world| {
        use std::num::NonZeroUsize;
        let funding = worth_execution::SerialRequest::from_memory(
            worth_execution::SerialMemoryBudget::new(Some(64 << 20)),
            worth_execution::CancellationSource::new().token(),
            None,
        );
        let request = worth_execution::ExecutionRequest::serial(&funding);
        let pins = world.home.storage().frontier_pins().unwrap();
        let count = || {
            pins.list(&request, None, NonZeroUsize::MAX)
                .unwrap()
                .pins()
                .len()
        };
        let before = count();
        let fork = world.fork("admin", ForkSpec::sandbox("pinned")).unwrap();
        assert_eq!(count(), before + 1);
        fork.discard(&world.auth("admin"))
            .map_err(|(_, denial)| denial)
            .unwrap();
        assert_eq!(count(), before);
    });
}
