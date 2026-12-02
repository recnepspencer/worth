//! Dual control: a teller proposes a ledger merge, and only a principal with
//! the auditor's merge ability lands it, on the digest it reviewed.
use worth_query_host::facade::audit::BranchAuditOperation as Audited;
use worth_query_host::facade::branches::{
    BranchAbility, BranchDenial, BranchRequestKey, MergeProposal, ProposeOutcome,
};
use worth_query_host::facade::product::WorthQueryProductBranch as Branch;

use super::ledger::*;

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
