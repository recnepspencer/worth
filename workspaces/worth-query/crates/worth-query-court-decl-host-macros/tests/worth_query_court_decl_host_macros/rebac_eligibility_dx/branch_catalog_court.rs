//! Named branches: cut, listed, resolved and deleted by whoever may.
use std::num::NonZeroUsize;

use worth_query_host::facade::branches::{
    BranchAbility, BranchDenial, BranchEntry, BranchName, RefSpec, TagName,
};
use worth_query_host::facade::forks::ForkSpec;

use super::forked_home::{on_each_medium, ForkedHome};
use super::*;

const PAGE: NonZeroUsize = NonZeroUsize::new(8).unwrap();

pub(super) fn named(name: &str) -> BranchName {
    BranchName::new(name).expect("a branch name")
}

/// Cut `name` from the serving branch's head.
pub(super) fn cut(world: &ForkedHome, name: &str) -> BranchEntry {
    let admin = world.session("admin");
    let branches = admin.branches();
    let head = branches.observe(admin.branch()).expect("the serving head");
    branches
        .create_branch(admin.branch(), &named(name), head.revision())
        .expect("a branch at the head")
}

pub(super) fn approved(session: &Session<'_>, document: &str) -> bool {
    session
        .query_page(
            SiteDocuments {
                site: SITE.to_owned(),
            },
            NonZeroUsize::new(2).unwrap(),
            None,
        )
        .expect("a reader reads the site")
        .rows()
        .iter()
        .any(|row| row.id == document && row.approved)
}

fn listed(session: &Session<'_>) -> Vec<String> {
    let mut names = Vec::new();
    let mut after = None;
    loop {
        let page = session
            .branches()
            .list_branches(after.as_deref(), NonZeroUsize::new(2).unwrap())
            .expect("an administrator lists branches");
        assert!(page.branches().len() <= 2);
        names.extend(page.branches().iter().map(|entry| entry.name().to_owned()));
        match page.next_after() {
            Some(next) => after = Some(next.to_owned()),
            None => return names,
        }
    }
}

#[test]
fn a_named_branch_is_its_own_copy_until_it_is_deleted() {
    on_each_medium("branch-named", |world| {
        let draft = cut(&world, "counsel/redline-1");
        let on_draft = |world: &ForkedHome, branch| {
            let alice = world.session("alice");
            approves(&alice.on_branch(branch), "D1")
        };
        assert!(on_draft(&world, draft.branch()));
        assert!(approved(
            &world.session("carol").on_branch(draft.branch()),
            "D1"
        ));
        assert!(
            !approved(&world.session("carol"), "D1"),
            "the Home is not changed"
        );

        let world = world.reopened();
        let admin = world.session("admin");
        let resolved = admin
            .branches()
            .resolve_ref(&RefSpec::Branch(named("counsel/redline-1")))
            .expect("the branch is still named");
        assert!(approved(
            &world.session("carol").on_branch(resolved.branch()),
            "D1"
        ));
        admin
            .branches()
            .delete_branch(&named("counsel/redline-1"))
            .expect("an unprotected branch is deleted");
        assert!(matches!(
            admin
                .branches()
                .resolve_ref(&RefSpec::Branch(named("counsel/redline-1"))),
            Err(BranchDenial::NotFound)
        ));
        // Its name is free again, for another branch.
        let again = cut(&world, "counsel/redline-1");
        assert_ne!(again.branch(), resolved.branch());
    });
}

#[test]
fn a_branch_is_cut_at_an_older_revision_that_is_still_retained() {
    on_each_medium("branch-older", |world| {
        let admin = world.session("admin");
        let branches = admin.branches();
        let before = branches.observe(admin.branch()).unwrap();
        assert!(approves(&world.session("alice"), "D1"));
        let old = branches
            .create_branch(admin.branch(), &named("before"), before.revision())
            .expect("the older revision is retained");
        let new = cut(&world, "after");
        assert!(!approved(
            &world.session("carol").on_branch(old.branch()),
            "D1"
        ));
        assert!(approved(
            &world.session("carol").on_branch(new.branch()),
            "D1"
        ));
        assert!(
            new.commit_generation() > old.commit_generation(),
            "a later commit has a higher generation"
        );
        assert!(matches!(
            branches.create_branch(admin.branch(), &named("before"), before.revision()),
            Err(BranchDenial::BranchAlreadyExists)
        ));
    });
}

/// The Home's closing checkpoint covers the revision before the branch is cut.
#[test]
fn a_branch_cut_behind_a_checkpoint_reopens() {
    on_each_medium("branch-behind-checkpoint", |world| {
        let admin = world.session("admin");
        let before = admin.branches().observe(admin.branch()).unwrap().revision();
        assert!(approves(&world.session("alice"), "D1"));
        drop(admin);
        let world = world.reopened();
        let admin = world.session("admin");
        let old = admin
            .branches()
            .create_branch(admin.branch(), &named("before"), before)
            .expect("the revision is retained across the checkpoint");
        assert!(approves(
            &world.session("alice").on_branch(old.branch()),
            "D1"
        ));
        drop(admin);
        let world = world.reopened();
        let admin = world.session("admin");
        let old = admin
            .branches()
            .resolve_ref(&RefSpec::Branch(named("before")))
            .expect("the branch is still named");
        assert!(approved(
            &world.session("carol").on_branch(old.branch()),
            "D1"
        ));
    });
}

#[test]
fn the_catalog_pages_branches_and_leaves_out_forks_and_tags() {
    on_each_medium("branch-list", |world| {
        for name in ["b", "a", "c/d"] {
            drop(cut(&world, name));
        }
        let fork = world
            .fork("admin", ForkSpec::sandbox("drill"))
            .expect("a fork");
        let admin = world.session("admin");
        admin
            .branches()
            .tag_frontier(&TagName::try_new("release/1").unwrap())
            .expect("a tag");
        let serving = admin.branches().observe(admin.branch()).unwrap();
        assert!(serving.is_serving());
        let mut expected = vec!["a", "b", "c/d", serving.name()];
        expected.sort_unstable();
        assert_eq!(listed(&admin), expected);

        let inside = fork
            .session(&world.principal("admin"), &world.scope())
            .expect("the fork is open");
        assert!(matches!(
            inside.branches().list_branches(None, PAGE),
            Err(BranchDenial::ForkConfined)
        ));
        assert!(matches!(
            admin.branches().observe(inside.branch()),
            Err(BranchDenial::ForkConfined)
        ));
    });
}

#[test]
fn only_the_named_abilities_reach_the_catalog() {
    on_each_medium("branch-ability", |world| {
        let draft = cut(&world, "draft");
        let bob = world.session("bob");
        let branches = bob.branches();
        let denied = |denial: BranchDenial| match denial {
            BranchDenial::AbilityDenied(ability) => ability,
            other => panic!("bob holds no such ability: {other}"),
        };
        assert_eq!(
            denied(branches.list_branches(None, PAGE).unwrap_err()),
            BranchAbility::ReadBranches
        );
        assert_eq!(
            denied(branches.disclose_head(draft.branch()).unwrap_err()),
            BranchAbility::ReadBranches
        );
        assert_eq!(
            denied(
                branches
                    .create_branch(draft.branch(), &named("mine"), draft.revision())
                    .unwrap_err()
            ),
            BranchAbility::CreateBranch
        );
        assert_eq!(
            denied(branches.delete_branch(&named("draft")).unwrap_err()),
            BranchAbility::DeleteBranch
        );
        assert_eq!(
            denied(
                branches
                    .tag_frontier(&TagName::try_new("mine").unwrap())
                    .unwrap_err()
            ),
            BranchAbility::TagFrontier
        );
        for reserved in ["refs/tags/x", "environment-x", "query-product-1"] {
            assert!(matches!(
                BranchName::new(reserved),
                Err(BranchDenial::ReservedName)
            ));
        }
        for invalid in ["", "a//b", "a b", "/a", "é"] {
            assert!(matches!(
                BranchName::new(invalid),
                Err(BranchDenial::InvalidName)
            ));
        }
        let admin = world.session("admin");
        assert!(matches!(
            admin.branches().delete_branch(&named(
                admin.branches().observe(admin.branch()).unwrap().name()
            )),
            Err(BranchDenial::ServingBranch)
        ));
    });
}

#[test]
fn a_disclosed_head_resolves_to_the_commit_it_names() {
    on_each_medium("branch-disclosed", |world| {
        let admin = world.session("admin");
        let disclosed = admin.branches().disclose_head(admin.branch()).unwrap();
        let before = admin.branches().observe(admin.branch()).unwrap();
        assert!(approves(&world.session("alice"), "D1"));
        let resolved = admin
            .branches()
            .resolve_ref(&RefSpec::History(disclosed))
            .expect("the commit is retained");
        assert_eq!(resolved.revision(), before.revision());
        assert_eq!(resolved.commit_generation(), before.commit_generation());
        assert_eq!(resolved.disclosed(), disclosed);
        assert_ne!(
            admin.branches().disclose_head(admin.branch()).unwrap(),
            disclosed,
            "the head has moved since"
        );
    });
}
