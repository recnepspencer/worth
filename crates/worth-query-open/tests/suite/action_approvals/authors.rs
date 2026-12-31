//! Subject authors across ordinary history and replayed merges.

use worth_query_decl::lowering::Value;
use worth_query_decl::Ability;
use worth_query_host::{
    Acted, ApprovalDiscard, BranchId, CommitId, GrantTarget, RefusalKind, Run, MAIN,
};
use worth_query_open::RamDisk;
use worth_query_ops::GateReadiness;
use worth_query_ops::OpsGovernanceTxExt;
use worth_query_ops::OpsGovernanceWriteExt;
use worth_query_ops::OpsReadinessExt;

use super::super::fixture::{grant, SCOPE};
use super::{Eco, Edit, Review, INPUT};

fn allow_edits(r: &Review) {
    grant(
        &r.home,
        ("merge", r.author.principal()),
        &[Ability::Merge],
        GrantTarget::Branch(MAIN),
    );
    for (name, editor) in [("other", &r.qa[0]), ("subject", &r.qa[2])] {
        grant(
            &r.home,
            (name, editor.principal()),
            &[Ability::Write],
            GrantTarget::Scope(SCOPE),
        );
        grant(
            &r.home,
            (&format!("{name}.branch"), editor.principal()),
            &[Ability::Write],
            GrantTarget::Branch(MAIN),
        );
    }
}

fn merged_revisions(unrelated_edits: i64) -> (Review, CommitId, BranchId) {
    let r = Review::new(&RamDisk::new());
    allow_edits(&r);
    let source = r.author.branches().create("source").unwrap();
    let replay = r.author.branches().create("replay").unwrap();
    let id = r.eco.id();
    r.qa[0].branches().switch(source).unwrap();
    let (other, _) = r.qa[0]
        .act(Run::fresh(id, Edit {}), |w, _| {
            w.insert(Eco {
                revision: 0,
                released: 0,
            })
        })
        .and_then(Acted::executed)
        .unwrap();
    for revision in 1..=unrelated_edits {
        r.qa[0]
            .act(Run::fresh(other, Edit {}), |w, _| {
                w.set(other, Eco::REVISION, revision)
            })
            .unwrap();
    }
    r.qa[2].branches().switch(source).unwrap();
    r.qa[2]
        .act(Run::fresh(id, Edit {}), |w, _| {
            w.set(r.eco, Eco::REVISION, 8)
        })
        .unwrap();
    // Diverge the target so the merge has two parents.
    r.author
        .act(Run::fresh(id, Edit {}), |w, _| {
            w.insert(Eco {
                revision: 2,
                released: 0,
            })
        })
        .unwrap();
    r.author
        .branches()
        .merge_branch(source, None, None)
        .unwrap();
    let merged = r.author.pin().unwrap().commit();
    (r, merged, replay)
}

#[test]
fn unrelated_row_editor_on_replayed_merge() {
    let (r, merged, replay) = merged_revisions(0);
    let _id = r.eco.id();
    let check = |branch| {
        let plan = r.author.plan_action(r.eco, INPUT).unwrap();
        for qa in &r.qa {
            qa.branches().switch(branch).unwrap();
            qa.branches()
                .approve(plan.proposal())
                .map(|vote| vote.outcome())
                .unwrap();
        }
        let readiness = r
            .author
            .branches()
            .approval_readiness(plan.proposal())
            .unwrap()
            .details()
            .approvals[0]
            .clone()
            .1;
        assert_eq!(
            readiness.verdict,
            GateReadiness::Pass,
            "{branch:?} {readiness:?}"
        );
        assert_eq!(readiness.approvers.len(), 2);
        let unrelated = Value::Entity(r.qa[0].principal());
        assert!(readiness
            .approvers
            .iter()
            .any(|field| field.value() == Some(&unrelated)));
        assert_eq!(readiness.discarded.len(), 1);
        assert_eq!(
            readiness.discarded[0].0.value(),
            Some(&Value::Entity(r.qa[2].principal()))
        );
        assert_eq!(
            readiness.discarded[0].1,
            ApprovalDiscard::AuthorCannotApprove
        );
    };
    check(MAIN);
    r.author.branches().switch(replay).unwrap();
    r.author.branches().cherry_pick(merged).unwrap();
    check(replay);
}

#[test]
fn missing_author_evidence_beyond_the_walk_limit_refuses_the_quorum() {
    let r = Review::new(&RamDisk::new());
    r.approve_pair();
    let (other, _) = r
        .author
        .act(Run::fresh(r.eco, Edit {}), |w, _| {
            w.insert(Eco {
                revision: 0,
                released: 0,
            })
        })
        .and_then(Acted::executed)
        .unwrap();
    let edit = |revision| {
        r.author
            .act(Run::fresh(other, Edit {}), |w, _| {
                w.set(other, Eco::REVISION, revision)
            })
            .unwrap();
    };
    // The empty root and both inserts already occupy three visits.
    for revision in 1..=1021 {
        edit(revision);
    }
    assert_eq!(r.readiness().verdict, GateReadiness::Pass);
    edit(1022);
    let readiness = r.readiness();
    assert_eq!(readiness.verdict, GateReadiness::Fail);
    assert_eq!(
        readiness.reason,
        Some(worth_query_ops::ReadinessReason::HistoryBoundExceeded)
    );
    assert_eq!(readiness.discarded.len(), 2);
    assert!(readiness
        .discarded
        .iter()
        .all(|(_, why)| *why == ApprovalDiscard::AuthorsUnknown));
    assert_eq!(r.release(None).unwrap_err().kind(), RefusalKind::Approval);
}

#[test]
fn a_short_branch_cannot_exceed_the_author_limit_through_a_replayed_merge() {
    let (r, merged, replay) = merged_revisions(1024);
    r.author.branches().switch(replay).unwrap();
    r.author.branches().cherry_pick(merged).unwrap();
    let _id = r.eco.id();
    let plan = r.author.plan_action(r.eco, INPUT).unwrap();
    for qa in &r.qa[..2] {
        qa.branches().switch(replay).unwrap();
        qa.branches()
            .approve(plan.proposal())
            .map(|vote| vote.outcome())
            .unwrap();
    }
    let readiness = r
        .author
        .branches()
        .approval_readiness(plan.proposal())
        .unwrap()
        .details()
        .approvals[0]
        .clone()
        .1;
    assert_eq!(readiness.verdict, GateReadiness::Fail);
    assert_eq!(
        readiness.reason,
        Some(worth_query_ops::ReadinessReason::HistoryBoundExceeded)
    );
    assert_eq!(readiness.discarded.len(), 2);
    assert!(readiness
        .discarded
        .iter()
        .all(|(_, why)| *why == ApprovalDiscard::AuthorsUnknown));
}

#[test]
fn linking_a_local_author_rejudges_pending_votes_in_both_directions() {
    let disk = RamDisk::new();
    let r = Review::new(&disk);
    r.approve_pair();
    assert_eq!(r.readiness().verdict, GateReadiness::Pass);
    let g = worth_query_ops::OpsHome::new(&r.home).governance();
    let old = r.author.principal();
    let other = r
        .home
        .govern(|tx| tx.set_principal(b"old-device", true))
        .unwrap()
        .0;
    let linked = r.qa[0].principal();
    r.home.govern(|tx| tx.link_principals(other, old)).unwrap();
    r.home
        .govern(|tx| tx.link_principals(other, linked))
        .unwrap();
    g.deactivate_principal(other).unwrap();
    r.home
        .govern_read(|tx| {
            assert!(tx.linked_principals(old)?.contains(&linked));
            assert!(tx.linked_principals(linked)?.contains(&old));
            Ok::<_, worth_query_host::Error>(())
        })
        .unwrap();
    assert_eq!(
        r.readiness().discarded[0].1,
        ApprovalDiscard::AuthorCannotApprove
    );
    assert!(r.release(None).is_err());
    r.approve(2);
    assert_eq!(r.readiness().verdict, GateReadiness::Pass);
    drop(r);
    let reopened = super::open(&disk);
    assert!(reopened
        .govern_read(|tx| tx.linked_principals(old))
        .unwrap()
        .contains(&linked));
}

#[test]
fn a_home_can_refuse_partial_author_evidence_after_two_commits() {
    use worth_query_open::{CursorKey, HomeConfig, RelationalLimits};
    let limits = RelationalLimits {
        author_commits: 2,
        ..Default::default()
    };
    let config = HomeConfig::new(super::HOME, super::clock(), CursorKey::new([7; 32]))
        .relational_limits(limits);
    let r = Review::on(super::configured(&RamDisk::new(), config));
    r.approve_pair();
    assert_eq!(r.readiness().verdict, GateReadiness::Pass);
    r.author
        .act(Run::fresh(r.eco, Edit {}), |w, _| {
            w.insert(Eco {
                revision: 0,
                released: 0,
            })
        })
        .and_then(Acted::executed)
        .unwrap();
    let readiness = r.readiness();
    assert_eq!(readiness.verdict, GateReadiness::Fail);
    assert_eq!(
        readiness.reason,
        Some(worth_query_ops::ReadinessReason::HistoryBoundExceeded)
    );
    assert_eq!(r.release(None).unwrap_err().kind(), RefusalKind::Approval);
}
