//! S19 `authorization_impact()`: a merge that grants a role shows the reviewer
//! which authority rules it moves, on the preview and on the sealed packet; a
//! merge that only edits what a rule asks about moves none.
use worth_query_host::facade::branches::{
    AuthorizationImpact, BranchRequestKey, PreviewOutcome, ProposeOutcome, SemanticChange,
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
        SemanticChange::Entity { entity, .. } | SemanticChange::Field { entity, .. } => {
            entity.kind().unwrap_or("?").to_owned()
        }
        SemanticChange::Workflow { workflow, .. } => workflow.clone(),
    };
    let mut moved: Vec<_> = (impact.changes().iter())
        .map(|one| (named(one.change()), one.rules().to_vec()))
        .collect();
    moved.sort();
    moved
}

#[test]
fn a_merge_that_grants_a_role_shows_the_rules_it_moves_and_an_approval_shows_none() {
    on_each_medium("authorization-impact", |world| {
        let roles = cut(&world, "roles").branch();
        assign(
            &world.session("admin").on_branch(roles),
            "carol-approves-d2",
            4,
            "approver",
            "D2",
        );
        let impact = previewed_impact(&world, roles).expect("a role grant moves rules");
        let moved = moved(&impact);
        let kinds: Vec<_> = moved.iter().map(|(kind, _)| kind.as_str()).collect();
        assert_eq!(kinds, ["Assignment", "Covers", "Holds"], "{moved:?}");
        let approval = "Approve on Document by ApprovalPolicy".to_owned();
        assert!(
            moved.iter().all(|(_, rules)| rules.contains(&approval)),
            "{moved:?}"
        );

        let hugo = world.session("hugo");
        let main = hugo.branch();
        let at = hugo.branches().observe(main).unwrap().revision();
        let ProposeOutcome::Proposed(proposal) = hugo
            .branches()
            .propose_merge(main, at, roles, BranchRequestKey::new("roles").unwrap())
            .unwrap()
        else {
            panic!("the proposal is clean");
        };
        let packet = hugo.branches().review_packet(proposal.id()).unwrap();
        assert_eq!(
            packet.authorization_impact(),
            Some(&impact),
            "the packet says the same"
        );

        let approved = cut(&world, "approved").branch();
        assert!(approves(&world.session("alice").on_branch(approved), "D1"));
        assert_eq!(
            previewed_impact(&world, approved),
            None,
            "approving moves no rule"
        );
    });
}
