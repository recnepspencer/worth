//! A directed change must respect the destination's current lineage.

use worth_query_host::facade::branches::{
    CherryPickOptions, CherryPickParent, ConflictKind, ConflictSubject, PatchOutcome, RefSpec,
};
use worth_query_host::facade::product::WorthQueryProductBranch as Branch;

use super::actions::Change;
use super::reconciliation::{at, birth, cut, edit, on_both, part, Session};
use super::*;

fn pick(agent: &Session<'_>, target: Branch, source: Branch) -> PatchOutcome {
    let origin = agent.clone().on_branch(source);
    let edge = RefSpec::History(origin.branches().disclose_head(source).unwrap());
    cut(agent, source, "keep-edge");
    origin
        .branches()
        .cherry_pick(
            target,
            at(agent, target),
            &edge,
            CherryPickParent::Single,
            CherryPickOptions::default(),
        )
        .unwrap()
}

#[test]
fn picking_an_amendment_against_a_target_split_reports_the_parent_name() {
    on_both("named-patch-split", |home, clock| {
        let agent = home.session(authenticated(home, clock));
        let main = agent.branch();
        birth(&agent, main, "parent", "parent");
        let parent = part(&agent, main, "parent").unwrap()[0].name;
        let side = cut(&agent, main, "amendment");
        cut(&agent, side, "keep-parent");
        edit(&agent, main, "parent", Change::Split(0));
        edit(&agent, side, "parent", Change::Amend(8));
        let revision = at(&agent, main);
        let outcome = pick(&agent, main, side);
        let PatchOutcome::Conflicted(preview) = outcome else {
            panic!("the target already split the patched parent");
        };
        let [conflict] = preview.conflicts() else {
            panic!("the split should own the conflict");
        };
        assert_eq!(conflict.kind(), ConflictKind::NamingConflict);
        assert!(matches!(
            conflict.subject(),
            ConflictSubject::Naming { name } if name.digest() == parent.as_bytes()
        ));
        assert_eq!(at(&agent, main), revision);
    });
}

#[test]
fn picking_a_group_does_not_move_a_member_out_of_its_target_group() {
    picking_competing_group("named-patch-group", false);
}

#[test]
fn picking_a_group_checks_target_ownership_from_before_the_patch_ranges() {
    picking_competing_group("named-patch-held-group", true);
}

fn picking_competing_group(label: &str, held_at_branch_point: bool) {
    on_both(label, |home, clock| {
        let agent = home.session(authenticated(home, clock));
        let main = agent.branch();
        birth(&agent, main, "member", "member");
        birth(&agent, main, "anchor", "anchor");
        if held_at_branch_point {
            edit(&agent, main, "anchor", Change::GroupWith("member".into()));
        }
        let side = cut(&agent, main, "incoming-group");
        if held_at_branch_point {
            edit(&agent, side, "anchor", Change::DissolveGroup);
            assert!(part(&agent, side, "member").unwrap()[0].assembly.is_none());
        } else {
            edit(&agent, main, "anchor", Change::GroupWith("member".into()));
        }
        cut(&agent, side, "keep-parent");
        let expected = part(&agent, main, "member").unwrap()[0].assembly.unwrap();
        edit(&agent, side, "member", Change::Group);
        assert_ne!(
            part(&agent, side, "member").unwrap()[0].assembly,
            Some(expected)
        );
        let revision = at(&agent, main);
        let outcome = pick(&agent, main, side);
        let PatchOutcome::Conflicted(preview) = outcome else {
            panic!("the target group still owns the incoming member: {outcome:?}");
        };
        let [conflict] = preview.conflicts() else {
            panic!("one naming conflict covers the competing groups");
        };
        assert_eq!(conflict.kind(), ConflictKind::NamingConflict);
        assert!(matches!(conflict.subject(), ConflictSubject::Naming { .. }));
        assert_eq!(at(&agent, main), revision);
        assert_eq!(
            part(&agent, main, "member").unwrap()[0].assembly,
            Some(expected)
        );
    });
}
