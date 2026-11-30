//! Immutable tags: what one binds, and that nothing moves or ends it.
use worth_query_host::facade::branches::{BranchDenial, FrontierTagging, RefSpec, TagName};
use worth_query_host::facade::forks::{ForkDenial, ForkOrigin, ForkSpec};

use super::branch_catalog_court::{approved, cut};
use super::forked_home::{on_each_medium, ForkedHome};
use super::*;

fn tag(name: &str) -> TagName {
    TagName::try_new(name).expect("a tag name")
}

fn tagged(world: &ForkedHome, name: &str) -> FrontierTagging {
    world
        .session("admin")
        .branches()
        .tag_frontier(&tag(name))
        .expect("the frontier is tagged")
}

#[test]
fn a_tag_binds_one_frontier_and_revision_for_good() {
    on_each_medium("tag-binding", |world| {
        let admin = world.session("admin");
        let at = admin.branches().observe(admin.branch()).unwrap();
        let first = tagged(&world, "release/v12");
        assert_eq!(first.revision(), at.revision());
        assert!(approves(&world.session("alice"), "D1"));
        assert!(matches!(
            admin.branches().tag_frontier(&tag("release/v12")),
            Err(BranchDenial::TagAlreadyExists)
        ));
        let second = tagged(&world, "release/v13");
        assert!(second.revision() > first.revision());
        assert_ne!(first.tag().frontier(), second.tag().frontier());
        assert!(second.tag().frontier().sequence() > first.tag().frontier().sequence());
        drop(admin);

        let world = world.reopened();
        let admin = world.session("admin");
        let resolved = admin
            .branches()
            .resolve_ref(&RefSpec::Tag(tag("release/v12")))
            .expect("the tag outlives the process");
        assert_eq!(
            resolved.tag(),
            Some(first.tag()),
            "bound to the same frontier"
        );
        assert_eq!(resolved.revision(), first.revision());
        assert_eq!(resolved.commit_generation(), at.commit_generation());
        assert!(matches!(
            admin.branches().tag_frontier(&tag("release/v12")),
            Err(BranchDenial::TagAlreadyExists)
        ));
        assert!(matches!(
            admin
                .branches()
                .resolve_ref(&RefSpec::Tag(tag("release/v14"))),
            Err(BranchDenial::NotFound)
        ));
    });
}

#[test]
fn a_tags_frontier_stays_pinned_and_a_refused_tagging_leaves_no_pin() {
    on_each_medium("tag-pin", |world| {
        let pinned = |world: &ForkedHome| {
            let funding = worth_execution::SerialRequest::from_memory(
                worth_execution::SerialMemoryBudget::new(Some(64 << 20)),
                worth_execution::CancellationSource::new().token(),
                None,
            );
            let request = worth_execution::ExecutionRequest::serial(&funding);
            let pins = world.home.storage().frontier_pins().unwrap();
            pins.list(&request, None, std::num::NonZeroUsize::MAX)
                .unwrap()
                .pins()
                .len()
        };
        let before = pinned(&world);
        tagged(&world, "release/v12");
        assert_eq!(pinned(&world), before + 1);
        for _ in 0..2 {
            assert!(world
                .session("admin")
                .branches()
                .tag_frontier(&tag("release/v12"))
                .is_err());
        }
        world
            .time
            .advance(std::time::Duration::from_secs(400 * 86_400));
        world
            .session("admin")
            .branches()
            .maintain_forks()
            .expect("maintenance runs");
        assert_eq!(
            pinned(&world),
            before + 1,
            "a tag's pin has no lease to end"
        );
        let world = world.reopened();
        tagged(&world, "release/v13");
        assert_eq!(pinned(&world), before + 2);
    });
}

#[test]
fn a_tag_never_moves_and_never_ends() {
    on_each_medium("tag-immutable", |world| {
        tagged(&world, "release/v12");
        let admin = world.session("admin");
        let resolved = admin
            .branches()
            .resolve_ref(&RefSpec::Tag(tag("release/v12")))
            .unwrap();
        assert!(
            !approves(&world.session("alice").on_branch(resolved.branch()), "D1"),
            "nobody writes on a tag"
        );
        assert!(
            world.home.close_branch(resolved.branch()).is_err(),
            "no other way of ending a branch ends a tag"
        );
        assert!(admin
            .branches()
            .set_protection(
                resolved.branch(),
                worth_query_host::facade::branches::BranchProtection::protected()
            )
            .is_err());
        let again = admin
            .branches()
            .resolve_ref(&RefSpec::Tag(tag("release/v12")))
            .unwrap();
        assert_eq!(again.tag(), resolved.tag());
        assert_eq!(again.branch(), resolved.branch());
    });
}

#[test]
fn a_fork_at_a_tag_starts_from_what_the_tag_binds() {
    on_each_medium("tag-fork", |world| {
        tagged(&world, "release/v12");
        assert!(approves(&world.session("alice"), "D1"));
        drop(cut(&world, "unrelated"));
        let world = world.reopened();
        let fork = world
            .fork(
                "admin",
                ForkSpec::sandbox("audit").origin(ForkOrigin::AtTag(tag("release/v12"))),
            )
            .expect("a fork at the tag");
        let carol = world.session("carol");
        assert!(approved(&carol, "D1"), "the Home has moved on");
        let inside = fork
            .session(&world.principal("admin"), &world.scope())
            .expect("the fork is open");
        assert!(
            !approved(&inside, "D1"),
            "the fork starts where the tag does"
        );
        assert!(matches!(
            world.fork(
                "admin",
                ForkSpec::sandbox("missing").origin(ForkOrigin::AtTag(tag("release/v99"))),
            ),
            Err(ForkDenial::Origin(BranchDenial::NotFound))
        ));
    });
}

#[test]
fn a_resolved_tag_revision_can_seed_a_named_branch() {
    on_each_medium("tag-branch", |world| {
        tagged(&world, "release/v12");
        assert!(approves(&world.session("alice"), "D1"));
        let world = world.reopened();
        let admin = world.session("admin");
        let branches = admin.branches();
        let resolved = branches
            .resolve_ref(&RefSpec::Tag(tag("release/v12")))
            .unwrap();
        let tag_head = branches.observe(resolved.branch()).unwrap();
        assert_ne!(tag_head.revision(), resolved.revision());
        let name = super::branch_catalog_court::named("release-audit");
        assert!(matches!(
            branches.create_branch(resolved.branch(), &name, tag_head.revision()),
            Err(BranchDenial::Catalog(_))
        ));
        let audit = branches
            .create_branch(resolved.branch(), &name, resolved.revision())
            .expect("the resolved tag revision seeds the branch");
        assert!(!approved(
            &world.session("carol").on_branch(audit.branch()),
            "D1"
        ));
        assert!(approves(
            &world.session("alice").on_branch(audit.branch()),
            "D1"
        ));
        assert!(!approved(
            &world.session("carol").on_branch(resolved.branch()),
            "D1"
        ));
    });
}
