//! A protected serving ledger takes no direct posting and advances only by a
//! merge an auditor lands. Only an auditor changes the rules.
use worth_query_host::facade::branches::{
    BranchAbility, BranchDenial, BranchProtection, MergeOutcome, PreviewOutcome,
};

use super::ledger::*;

fn protect(ledger: &Ledger) {
    let supervisor = ledger.principal(SUPERVISOR);
    let session = ledger.bank.branch_session(&supervisor).unwrap();
    let rules = BranchProtection::protected()
        .forbid_direct_writes()
        .require_merge_ability();
    let set = session
        .branches()
        .set_protection(session.branch(), rules)
        .expect("an auditor protects the serving ledger");
    assert_eq!(set.rules, rules);
}

/// `who` previews the draft into the serving ledger and merges what it saw.
fn merge(ledger: &Ledger, who: usize, draft: &str) -> Result<MergeOutcome, BranchDenial> {
    let principal = ledger.principal(who);
    let session = ledger.bank.branch_session(&principal).unwrap();
    let branches = session.branches();
    let main = session.branch();
    let draft = branches
        .resolve_ref(&worth_query_host::facade::branches::RefSpec::Branch(named(
            draft,
        )))?
        .branch();
    let PreviewOutcome::Preview(preview) = branches.preview_merge(main, draft)? else {
        panic!("the preview decides");
    };
    branches.merge(main, draft, &preview.review().expect("a whole preview"))
}

#[test]
fn a_protected_ledger_refuses_direct_postings_and_advances_by_an_auditor_merge() {
    on_each_medium("protected-main", |ledger| {
        let draft = ledger.cut("draft");
        protect(&ledger);
        let owner = ledger.owner_account;
        let direct = ledger.withdraw(owner, 700, "direct", None);
        assert!(
            matches!(&direct, Posted::Refused(cause) if cause.contains("Protection")),
            "{direct:?}"
        );
        assert_eq!(
            ledger.withdraw(owner, 700, "on-draft", Some(draft)),
            Posted::Committed
        );

        let ledger = ledger.reopened();
        let again = ledger.withdraw(owner, 700, "direct-again", None);
        assert!(
            matches!(&again, Posted::Refused(cause) if cause.contains("Protection")),
            "the rules outlive a reopen: {again:?}"
        );
        let teller = merge(&ledger, TELLER, "draft");
        assert!(
            matches!(teller, Err(BranchDenial::RebacReachInsufficient)),
            "{teller:?}"
        );
        assert_eq!(ledger.balance(OWNER, owner), OPENING);

        let merged = merge(&ledger, SUPERVISOR, "draft").expect("an auditor merges");
        assert!(matches!(merged, MergeOutcome::Merged { .. }), "{merged:?}");
        assert_eq!(ledger.balance(OWNER, owner), OPENING - 700);
    });
}

#[test]
fn only_an_auditor_changes_the_serving_ledgers_protection() {
    on_each_medium("protection-rules", |ledger| {
        for who in [TELLER, OWNER, STRANGER] {
            let principal = ledger.principal(who);
            let session = ledger.bank.branch_session(&principal).unwrap();
            let refused = session.branches().set_protection(
                session.branch(),
                BranchProtection::protected().forbid_direct_writes(),
            );
            assert!(
                matches!(
                    refused,
                    Err(BranchDenial::AbilityDenied(
                        BranchAbility::AdministerBranchProtection
                    ))
                ),
                "{refused:?}"
            );
        }
        let owner = ledger.owner_account;
        assert_eq!(
            ledger.withdraw(owner, 100, "still-open", None),
            Posted::Committed
        );
    });
}
