//! A measured child remains an ordinary subject for approvals and merge choices.
use super::super::program::{BankOp, Reprice};
use super::{act_teller, add, diverge, member, opened, pair, reader_of, TELLER};
use worth_query_host::{Acted, ApprovalOutcome, Run, Side, SnapshotRead};
use worth_query_ops::OpsReadinessExt;
use worth_query_ops::{GateReadiness, ReadinessReason};
#[test]
fn action_approval_on_a_measured_child_binds_its_source_fields() {
    let (home, author, owner) = opened();
    let row = add(&author, owner, 100);
    let reviewer = member(&home, "reviewer", TELLER);
    let request = Reprice {
        allocation: row,
        cents: 70,
    };
    let plan = author.review_action(request).unwrap();
    assert_eq!(
        reviewer
            .branches()
            .approve(plan.proposal())
            .map(|vote| vote.outcome())
            .unwrap(),
        ApprovalOutcome::Counted
    );
    assert_eq!(
        author
            .branches()
            .approval_readiness(plan.proposal())
            .unwrap()
            .details()
            .approvals[0]
            .clone()
            .1
            .verdict,
        GateReadiness::Pass
    );
    author
        .act(Run::approved(&plan))
        .and_then(Acted::executed)
        .unwrap();
    let pin = author.pin().unwrap();
    assert_eq!(pin.row(row).unwrap().usd_cents, 70);
    assert_eq!(pair(&pin, owner, 7), (1, 70));
    let changed = author
        .branches()
        .approval_readiness(plan.proposal())
        .unwrap();
    assert_eq!(
        changed.details().approvals[0].1.verdict,
        GateReadiness::Fail
    );
    assert_eq!(
        changed.details().approvals[0].1.reason,
        Some(ReadinessReason::CaseChanged("cents"))
    );
}

#[test]
fn action_approval_hides_measured_children_exactly_like_absent_ones() {
    let (home, author, owner) = opened();
    let another =
        super::open_account(&author, super::NORTH, super::open_hub(&author), "bea").account;
    let reader = reader_of(&home, "reader", another);
    let hidden = add(&author, owner, 10);
    let absent = add(&author, owner, 20);
    let plans = [hidden, absent].map(|r| {
        author
            .review_action(Reprice {
                allocation: r,
                cents: 7,
            })
            .unwrap()
    });
    act_teller(&author, [BankOp::DeleteAllocation { allocation: absent }]).unwrap();
    for plan in plans {
        let id = plan.subject();
        assert!(
            matches!(reader.review_action(Reprice { allocation: id, cents: 7 }), Err(ref __e) if __e.not_found() == Some(id.id()))
        );
        assert!(
            matches!(reader.branches().approve(plan.proposal()).map(|vote|vote.outcome()), Err(ref __e) if __e.not_found() == Some(id.id()))
        );
        let result = reader
            .branches()
            .approval_readiness(plan.proposal())
            .unwrap()
            .details()
            .approvals[0]
            .clone()
            .1;
        assert_eq!(result.verdict, GateReadiness::Unknown);
        assert_eq!(result.reason, Some(ReadinessReason::SubjectUnavailable));
        assert!(result.approvers.is_empty() && result.discarded.is_empty());
    }
}

#[test]
fn merge_review_resumes_a_measured_child_modify_delete_choice() {
    let (_home, teller, owner) = opened();
    let row = add(&teller, owner, 100);
    let (source, preview) = diverge(
        &teller,
        [BankOp::SetAllocationCents {
            allocation: row,
            usd_cents: 70,
        }],
        [BankOp::DeleteAllocation { allocation: row }],
    );
    assert!(preview
        .conflicts()
        .iter()
        .any(|c| matches!(c, worth_query_host::Conflict::Delete { .. })));
    let mut choices = preview.clone_merge().unwrap();
    let conflict = preview
        .conflicts()
        .iter()
        .find(|c| matches!(c, worth_query_host::Conflict::Delete { .. }))
        .unwrap();
    assert_eq!(conflict.entity(), row.id());
    choices
        .resolve(conflict, worth_query_host::Side::Source)
        .unwrap();
    let branches = teller.branches();
    let resolved = {
        let mut _r = choices.clone_merge().unwrap();
        _r.refresh().unwrap();
        _r
    };
    assert!(resolved.conflicts().is_empty());
    let _ = branches.save_merge_review_choices(&choices).unwrap();
    let draft = branches.resume_merge_review(source).unwrap().unwrap();
    let (resumed, digest) = (draft.clone_merge().unwrap(), draft.digest().unwrap());
    assert_eq!(
        {
            let mut _r = resumed.clone_merge().unwrap();
            _r.refresh().unwrap();
            _r
        }
        .digest()
        .unwrap(),
        resolved.digest().unwrap()
    );
    assert_eq!(digest, resolved.digest().unwrap());
    assert_eq!(pair(&teller.pin().unwrap(), owner, 7), (0, 0));
    branches
        .ref_transaction()
        .unwrap()
        .land(resumed.clone_merge().unwrap(), None)
        .unwrap();
    let pin = teller.pin().unwrap();
    assert_eq!(pin.row(row).unwrap().usd_cents, 70);
    assert_eq!(pair(&pin, owner, 7), (1, 70));
}

#[test]
fn merge_review_can_save_a_whole_measured_child_placement() {
    use super::super::program::{home, open_account, open_hub, HUB, NORTH, SOUTH};
    let home = home();
    let teller = member(&home, "teller", TELLER);
    let bank = open_account(&teller, NORTH, open_hub(&teller), "ada");
    let row = add(&teller, bank.account, 100);
    // Move the isolated customer with the account. Both class moves also
    // move the allocation, which gets its own whole-row placement choice.
    let (source, review) = diverge(
        &teller,
        [
            BankOp::MoveCustomerScope {
                customer: bank.customer,
                scope: SOUTH,
            },
            BankOp::MoveAccountScope {
                account: bank.account,
                scope: SOUTH,
            },
        ],
        [
            BankOp::MoveCustomerScope {
                customer: bank.customer,
                scope: HUB,
            },
            BankOp::MoveAccountScope {
                account: bank.account,
                scope: HUB,
            },
        ],
    );
    let conflict = review
        .conflicts()
        .iter()
        .find(|c| c.entity() == row.id())
        .unwrap();
    assert!(matches!(
        conflict,
        worth_query_host::Conflict::Relation { .. }
    ));
    let mut choices = review.clone_merge().unwrap();
    choices.resolve(conflict, Side::Target).unwrap();
    let branches = teller.branches();
    let digest = {
        let mut _r = choices.clone_merge().unwrap();
        _r.refresh().unwrap();
        _r
    }
    .digest()
    .unwrap();
    let _ = branches.save_merge_review_choices(&choices).unwrap();
    assert_eq!(
        branches
            .resume_merge_review(source)
            .unwrap()
            .unwrap()
            .digest()
            .unwrap(),
        digest
    );
}
