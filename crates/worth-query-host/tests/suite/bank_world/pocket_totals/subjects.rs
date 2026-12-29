//! A measured child remains an ordinary subject for approvals and merge choices.
use super::super::program::Reprice;
use super::{act, add, diverge, member, opened, pair, reader_of, Allocation, Teller, TELLER};
use worth_query_host::{
    Acted, ApprovalOutcome, ConflictKind, Error, GateReadiness, ReadinessReason, Run, Side,
};

#[test]
fn action_approval_on_a_measured_child_binds_its_source_fields() {
    let (home, author, owner) = opened();
    let row = add(&author, owner, 100);
    let reviewer = member(&home, "reviewer", TELLER);
    let request = Reprice { cents: 70 };
    let plan = author.preview_action(row.id(), request).unwrap();
    assert_eq!(
        reviewer
            .branches()
            .approve(plan.proposal())
            .map(|vote| vote.outcome)
            .unwrap(),
        ApprovalOutcome::Counted
    );
    assert_eq!(
        author
            .approval_readiness(plan.proposal())
            .unwrap()
            .approvals
            .remove(0)
            .1
            .verdict,
        GateReadiness::Pass
    );
    author
        .act_approved(Run::Fresh, &plan, None, |w, input| {
            w.set(row, Allocation::USD_CENTS, input.cents)
        })
        .and_then(Acted::executed)
        .unwrap();
    let pin = author.pin().unwrap();
    assert_eq!(pin.row(row).unwrap().usd_cents, 70);
    assert_eq!(pair(&pin, owner, 7), (1, 70));
    assert_eq!(
        author
            .approval_readiness(plan.proposal())
            .unwrap_err()
            .kind(),
        worth_query_host::RefusalKind::StalePlan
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
    let request = Reprice { cents: 7 };
    let plans = [hidden, absent].map(|r| author.preview_action(r.id(), request).unwrap());
    act::<Teller, _>(&author, |w| w.delete(absent)).unwrap();
    for plan in plans {
        let id = plan.subject();
        assert!(
            matches!(reader.preview_action(id, request), Err(Error::NotFound(row)) if row == id)
        );
        assert!(
            matches!(reader.branches().approve(plan.proposal()).map(|vote|vote.outcome), Err(Error::NotFound(row)) if row == id)
        );
        let result = reader
            .approval_readiness(plan.proposal())
            .unwrap()
            .approvals
            .remove(0)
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
        |w| w.set(row, Allocation::USD_CENTS, 70),
        |w| w.delete(row),
    );
    assert!(preview
        .conflicts()
        .iter()
        .any(|c| c.kind() == ConflictKind::ModifyDelete));
    let mut choices = preview.resolutions();
    let conflict = &preview.lifecycle_conflicts()[0];
    assert_eq!(conflict.entity(), row.id());
    preview
        .choose_lifecycle(&mut choices, conflict, worth_query_host::Side::Source)
        .unwrap();
    let branches = teller.branches();
    let resolved = branches.preview_merge(source, Some(&choices)).unwrap();
    assert!(resolved.conflicts().is_empty());
    branches
        .save_merge_review_choices(source, &choices, resolved.digest())
        .unwrap();
    let draft = branches.resume_merge_review(source).unwrap().unwrap();
    let (resumed, digest) = (draft.resolutions(), draft.digest());
    assert_eq!(
        branches
            .preview_merge(source, Some(&resumed))
            .unwrap()
            .digest(),
        resolved.digest()
    );
    assert_eq!(digest, resolved.digest());
    assert_eq!(pair(&teller.pin().unwrap(), owner, 7), (0, 0));
    branches
        .merge_branch(source, Some(&resumed), Some(digest), None)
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
        |w| {
            w.move_scope(bank.customer, SOUTH)?;
            w.move_scope(bank.account, SOUTH)
        },
        |w| {
            w.move_scope(bank.customer, HUB)?;
            w.move_scope(bank.account, HUB)
        },
    );
    let conflict = review
        .conflicts()
        .iter()
        .find(|c| c.entity() == row.id())
        .unwrap();
    assert_eq!(conflict.kind(), ConflictKind::PlacementConflict);
    let mut choices = review.resolutions();
    review
        .choose_edge(&mut choices, conflict, Side::Target)
        .unwrap();
    let branches = teller.branches();
    let digest = branches
        .preview_merge(source, Some(&choices))
        .unwrap()
        .digest();
    branches
        .save_merge_review_choices(source, &choices, digest)
        .unwrap();
    assert_eq!(
        branches
            .resume_merge_review(source)
            .unwrap()
            .unwrap()
            .digest(),
        digest
    );
}
