//! S19 `authorization_impact()`: a merge, pick or revert that grants a role shows
//! the reviewer which authority rules it moves, on the preview, the outcome and
//! the sealed packet. An edit of a record a rule's path passes through, in either
//! direction, moves that rule; one a path only ends at moves none.
use worth_query_host::facade::branches::{
    AuthorizationImpact, BranchRequestKey, CherryPickOptions, CherryPickParent, PatchOutcome,
    PreviewOutcome, ProposeOutcome, RefSpec, SemanticChange,
};
use worth_query_host::facade::product::WorthQueryProductBranch as Branch;

use super::branch_catalog_court::cut;
use super::forked_home::{on_each_medium, ForkedHome};
use super::*;

/// What hugo's preview of merging `draft` into the serving branch says moves.
fn previewed_impact(world: &ForkedHome, draft: Branch) -> Option<AuthorizationImpact> {
    let hugo = world.session("hugo");
    match hugo.branches().preview_merge(hugo.branch(), draft) {
        Ok(PreviewOutcome::Preview(preview)) => preview.authorization_impact().cloned(),
        other => panic!("the preview decides: {other:?}"),
    }
}

/// The relation or record kind each moved change is of, with the rules it moves.
fn moved(impact: &AuthorizationImpact) -> Vec<(String, Vec<String>)> {
    let named = |change: &SemanticChange| match change {
        SemanticChange::Relation { relation, .. } => relation.clone(),
        SemanticChange::Entity { entity, .. }
        | SemanticChange::Field { entity, .. }
        | SemanticChange::SecretField { entity, .. } => entity.kind().unwrap_or("?").to_owned(),
        SemanticChange::Workflow { workflow, .. } => workflow.clone(),
        SemanticChange::RelationField { kind, .. } => kind.clone(),
        SemanticChange::Naming { .. } => panic!("naming has no authorization rule"),
    };
    let mut moved: Vec<_> = (impact.changes().iter())
        .map(|one| (named(one.change()), one.rules().to_vec()))
        .collect();
    moved.sort();
    moved
}

/// The kinds a role grant moves, each moving the approval rule.
fn grants_a_role(impact: &AuthorizationImpact) {
    let moved = moved(impact);
    let kinds: Vec<_> = moved.iter().map(|(kind, _)| kind.as_str()).collect();
    assert_eq!(kinds, ["Assignment", "Covers", "Holds"], "{moved:?}");
    let approval = "Approve on Document by ApprovalPolicy".to_owned();
    assert!(
        moved.iter().all(|(_, rules)| rules.contains(&approval)),
        "{moved:?}"
    );
}

/// The impact a pick or revert outcome carries.
fn patched_impact(outcome: PatchOutcome) -> AuthorizationImpact {
    match outcome {
        PatchOutcome::Applied { patched, .. } => patched
            .authorization_impact()
            .cloned()
            .expect("a role grant moves rules"),
        other => panic!("the change applies: {other:?}"),
    }
}

#[test]
fn a_merge_that_grants_a_role_shows_the_rules_it_moves_on_preview_and_packet() {
    on_each_medium("authorization-impact", |world| {
        let roles = cut(&world, "roles").branch();
        let admin = world.session("admin").on_branch(roles);
        assign(&admin, "carol-approves-d2", 4, "approver", "D2");
        let impact = previewed_impact(&world, roles).expect("a role grant moves rules");
        grants_a_role(&impact);

        let hugo = world.session("hugo");
        let main = hugo.branch();
        let at = hugo.branches().observe(main).unwrap().revision();
        let key = BranchRequestKey::new("roles").unwrap();
        let ProposeOutcome::Proposed(proposal) =
            hugo.branches().propose_merge(main, at, roles, key).unwrap()
        else {
            panic!("the proposal is clean");
        };
        let packet = hugo.branches().review_packet(proposal.id()).unwrap();
        assert_eq!(
            packet.authorization_impact(),
            Some(&impact),
            "the packet says the same"
        );
    });
}

#[test]
fn a_pick_and_a_revert_of_a_role_grant_show_the_rules_they_move() {
    on_each_medium("authorization-impact-patch", |world| {
        let roles = cut(&world, "roles").branch();
        let admin = world.session("admin").on_branch(roles);
        assign(&admin, "carol-approves-d2", 4, "approver", "D2");
        let hugo = world.session("hugo");
        let main = hugo.branch();
        let at = hugo.branches().observe(main).unwrap().revision();
        let parent = CherryPickParent::Single;
        let options = CherryPickOptions::default();
        let picked = hugo
            .branches()
            .cherry_pick(main, at, &RefSpec::Head(roles), parent, options);
        grants_a_role(&patched_impact(picked.expect("the grant is picked")));
        let at = hugo.branches().observe(main).unwrap().revision();
        let reverted = hugo
            .branches()
            .revert_commit(main, at, &RefSpec::Head(main), parent);
        grants_a_role(&patched_impact(reverted.expect("the pick is reverted")));
    });
}

#[test]
fn an_approval_moves_only_the_rule_whose_path_passes_through_its_document() {
    on_each_medium("authorization-impact-paths", |world| {
        // Approval ends at the document, so approving moves nothing of it; the
        // oversight path arrives at the document by `Covers` and leaves it, in
        // reverse, along `Publishes` to its site.
        let approved = cut(&world, "approved").branch();
        assert!(approves(&world.session("alice").on_branch(approved), "D1"));
        let impact = previewed_impact(&world, approved).expect("a reverse path runs through D1");
        let oversight = "OverseeSite on Site by OversightPolicy".to_owned();
        assert_eq!(moved(&impact), [("Document".to_owned(), vec![oversight])]);
    });
}
