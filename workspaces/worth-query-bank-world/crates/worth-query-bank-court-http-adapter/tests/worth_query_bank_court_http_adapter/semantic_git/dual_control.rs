//! Dual control: a teller proposes a ledger merge, and only a principal with
//! the auditor's merge ability lands it, on the digest it reviewed.
use bank_server::serving_ledger_protection;
use worth_query_host::facade::audit::BranchAuditOperation as Audited;
use worth_query_host::facade::branches::{
    BranchAbility, BranchDenial, BranchProtectionDenial, BranchRequestKey, MergeDenial,
    MergeProposal, ProposeOutcome, ResumedReview,
};
use worth_query_host::facade::product::WorthQueryProductBranch as Branch;
use worth_query_host::facade::WorthQueryUserFacingRefusal;

use super::ledger::*;

const DISTINCT_APPROVER_REQUIRED: &str = "world.branch_protection.distinct_approver_required";

fn key(text: &str) -> BranchRequestKey {
    BranchRequestKey::new(text).unwrap()
}

/// The teller proposes merging `draft` into the serving branch.
fn proposed(ledger: &Ledger, draft: Branch) -> MergeProposal<bank_domain::schema::BankSchema> {
    let teller = ledger.principal(TELLER);
    let session = ledger.bank.branch_session(&teller).unwrap();
    let main = session.branch();
    let at = session.branches().observe(main).unwrap().revision();
    match session
        .branches()
        .propose_merge(main, at, draft, key("propose"))
    {
        Ok(ProposeOutcome::Proposed(proposal)) => proposal,
        Ok(_) => panic!("a clean draft is proposed, not conflicted or resumed"),
        Err(denied) => panic!("a teller proposes: {denied:?}"),
    }
}

/// `who` approves `proposal` on the digest the teller's review packet carries.
fn approve(
    ledger: &Ledger,
    who: usize,
    proposal: &MergeProposal<bank_domain::schema::BankSchema>,
) -> Result<(), BranchDenial> {
    let reader = ledger.principal(TELLER);
    let session = ledger.bank.branch_session(&reader).unwrap();
    let main = session.branch();
    let reviewed = session.branches().review_packet(proposal.id())?.digest();
    let at = session.branches().observe(main).unwrap().revision();
    let approver = ledger.principal(who);
    let session = ledger.bank.branch_session(&approver).unwrap();
    session
        .branches()
        .approve_merge(main, proposal, reviewed, at, key(&format!("approve-{who}")))
        .map(drop)
}

#[test]
fn a_teller_proposes_and_only_a_principal_holding_the_merge_ability_approves() {
    on_each_medium("dual-control", |ledger| {
        let draft = ledger.cut("draft");
        let owner = ledger.owner_account;
        assert_eq!(
            ledger.withdraw(owner, 4_000, "on-draft", Some(draft)),
            Posted::Committed
        );
        let proposal = proposed(&ledger, draft);
        let main = ledger.main();
        let at = ledger.revision(main);

        // A teller reads branches but holds no merge ability, so it lands only
        // what it reaches: it views no customer's account, and no posting.
        let teller = approve(&ledger, TELLER, &proposal);
        assert!(
            matches!(teller, Err(BranchDenial::RebacReachInsufficient)),
            "{teller:?}"
        );
        let auditor = approve(&ledger, AUDITOR, &proposal);
        assert!(
            matches!(
                auditor,
                Err(BranchDenial::AbilityDenied(BranchAbility::ReadBranches))
            ),
            "an auditor that reads no branch approves nothing: {auditor:?}"
        );
        assert_eq!(
            ledger.revision(main),
            at,
            "no refused approval moved the ledger"
        );
        assert_eq!(ledger.balance(OWNER, owner), OPENING);

        approve(&ledger, SUPERVISOR, &proposal).expect("the supervisor approves");
        assert_eq!(ledger.balance(OWNER, owner), OPENING - 4_000);
        let ledger = ledger.reopened();
        assert_eq!(ledger.balance(OWNER, owner), OPENING - 4_000);

        // Who proposed, who was refused and who approved is on the record.
        let supervisor = ledger.principal(SUPERVISOR);
        let session = ledger.bank.branch_session(&supervisor).unwrap();
        let trail = session.branches().audit_log(None, 64).unwrap();
        let did = |operation, who: usize, refused: bool| {
            trail.iter().any(|entry| {
                entry.operation() == Some(operation)
                    && entry.principal().1 == ledger.subject(who)
                    && entry.refusal_code().is_some() == refused
            })
        };
        assert!(did(Audited::ProposeMerge, TELLER, false));
        assert!(did(Audited::ApproveMerge, TELLER, true));
        assert!(did(Audited::ApproveMerge, AUDITOR, true));
        assert!(did(Audited::ApproveMerge, SUPERVISOR, false));
        assert!(!did(Audited::ApproveMerge, TELLER, false));
    });
}

#[test]
fn an_approval_after_the_ledger_moved_is_refused_and_moves_nothing() {
    on_each_medium("stale-approval", |ledger| {
        let draft = ledger.cut("draft");
        let owner = ledger.owner_account;
        assert_eq!(
            ledger.withdraw(owner, 1_000, "on-draft", Some(draft)),
            Posted::Committed
        );
        let proposal = proposed(&ledger, draft);
        let reader = ledger.principal(TELLER);
        let session = ledger.bank.branch_session(&reader).unwrap();
        let reviewed = session
            .branches()
            .review_packet(proposal.id())
            .unwrap()
            .digest();
        let main = session.branch();
        let seen = session.branches().observe(main).unwrap().revision();
        drop(session);
        assert_eq!(
            ledger.withdraw(owner, 500, "on-main", None),
            Posted::Committed
        );
        let moved = ledger.revision(main);

        let supervisor = ledger.principal(SUPERVISOR);
        let session = ledger.bank.branch_session(&supervisor).unwrap();
        let refused =
            session
                .branches()
                .approve_merge(main, &proposal, reviewed, seen, key("late"));
        assert!(
            matches!(refused, Err(BranchDenial::ReviewedTargetMoved { current }) if current == moved),
            "{refused:?}"
        );
        assert_eq!(ledger.revision(main), moved);
        assert_eq!(ledger.balance(OWNER, owner), OPENING - 500);
    });
}

#[test]
fn a_proposer_cannot_approve_its_own_merge_across_reopen_and_a_distinct_supervisor_lands_it() {
    on_each_medium("dual-control-distinct-approver", |ledger| {
        let draft = ledger.cut("draft");
        let owner = ledger.owner_account;
        let supervisor = ledger.principal(SUPERVISOR);
        let session = ledger.bank.branch_session(&supervisor).unwrap();
        let main = session.branch();
        session
            .branches()
            .set_protection(main, serving_ledger_protection())
            .expect("an auditor installs dual-control protection");
        drop(session);

        assert_eq!(
            ledger.withdraw(owner, 2_500, "on-draft", Some(draft)),
            Posted::Committed
        );

        // Supervisor holds both Teller and Auditor abilities, and proposes.
        let session = ledger.bank.branch_session(&supervisor).unwrap();
        let at = session.branches().observe(main).unwrap().revision();
        let ProposeOutcome::Proposed(proposal) = session
            .branches()
            .propose_merge(main, at, draft, key("self-proposal"))
            .expect("supervisor proposes merge")
        else {
            panic!("a clean draft proposes directly");
        };
        let review_id = proposal.id();
        let reviewed = session
            .branches()
            .review_packet(review_id)
            .unwrap()
            .digest();
        let refused = session
            .branches()
            .approve_merge(main, &proposal, reviewed, at, key("self-approve"))
            .unwrap_err();
        assert_distinct_approver_required(&refused);
        assert_eq!(session.branches().observe(main).unwrap().revision(), at);
        let audit = session.branches().audit_log(None, 64).unwrap();
        let last = audit.last().expect("refusal is audited");
        assert_eq!(last.operation(), Some(Audited::ApproveMerge));
        assert_eq!(last.principal().1, ledger.subject(SUPERVISOR));
        assert_eq!(last.refusal_code(), Some(DISTINCT_APPROVER_REQUIRED));
        drop(session);

        // Cold Directory close & reopen preserves proposer authorship and protection.
        let ledger = ledger.reopened();
        let supervisor = ledger.principal(SUPERVISOR);
        let session = ledger.bank.branch_session(&supervisor).unwrap();
        let main = session.branch();
        let ResumedReview::Proposed(proposal) = session
            .branches()
            .resume_review(review_id)
            .expect("the proposed review survives reopen")
        else {
            panic!("the review remains proposed after reopen");
        };
        let refused_again = session
            .branches()
            .approve_merge(main, &proposal, reviewed, at, key("self-approve-reopened"))
            .unwrap_err();
        assert_distinct_approver_required(&refused_again);
        assert_eq!(session.branches().observe(main).unwrap().revision(), at);
        drop(session);

        // A genuinely distinct supervisor approves and lands the merge.
        let second = ledger.principal(SECOND_SUPERVISOR);
        let session = ledger.bank.branch_session(&second).unwrap();
        let approved = session
            .branches()
            .approve_merge(main, &proposal, reviewed, at, key("distinct-approve"))
            .expect("a distinct auditor lands the merge");
        assert!(approved.settled_revision() > at);
        drop(session);
        assert_eq!(ledger.balance(OWNER, owner), OPENING - 2_500);
        let ledger = ledger.reopened();
        assert_eq!(ledger.balance(OWNER, owner), OPENING - 2_500);
    });
}

fn assert_distinct_approver_required(denial: &BranchDenial) {
    assert!(
        matches!(
            denial,
            BranchDenial::Merge(MergeDenial::Protected(
                BranchProtectionDenial::DistinctApproverRequired
            ))
        ),
        "{denial:?}"
    );
    assert_eq!(
        denial.user_summary().code(),
        Some(DISTINCT_APPROVER_REQUIRED)
    );
}
