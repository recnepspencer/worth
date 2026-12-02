//! S8 across paired estates: two ledgers that differ only in an account a
//! principal may not view answer that principal alike, refusals included.
use bank_server::disclosed_accounts;
use worth_query_host::facade::branches::{BranchDenial, BranchRequestKey, RefSpec};
use worth_query_host::facade::WorthQueryUserFacingRefusal;

use super::ledger::*;

/// Two ledgers whose drafts both debit the owner's account. The second's also
/// debits the neighbour's, which only the neighbour views.
fn paired(recipe: &str, check: impl Fn([&Ledger; 2])) {
    let [alike, other] = ["alike", "other"].map(|side| {
        let ledger = Ledger::in_memory(&format!("{recipe}-{side}"));
        let draft = ledger.cut("draft");
        let owner = ledger.owner_account;
        assert_eq!(
            ledger.withdraw(owner, 1_200, "owner", Some(draft)),
            Posted::Committed
        );
        ledger
    });
    let draft = other.branch("draft");
    let hidden = other.withdraw(other.neighbour_account, 3_300, "neighbour", Some(draft));
    assert_eq!(hidden, Posted::Committed);
    check([&alike, &other]);
}

/// Everything `who` is told of the draft against the serving ledger, both
/// ways round, as a refusal's end-user rendering where it is refused.
fn told(ledger: &Ledger, who: usize) -> String {
    let principal = ledger.principal(who);
    let session = ledger.bank.branch_session(&principal).unwrap();
    let branches = session.branches();
    let (main, draft) = (
        RefSpec::Head(session.branch()),
        RefSpec::Branch(named("draft")),
    );
    let scope = disclosed_accounts();
    let mut told = String::new();
    for (from, to) in [(&main, &draft), (&draft, &main)] {
        told.push_str(&shown(branches.diff_within(&scope, from, to)));
        told.push_str(&shown(branches.preview_merge_within(&scope, from, to)));
        told.push_str(&shown(branches.diff(from, to)));
    }
    told
}

fn shown<T: std::fmt::Debug>(answer: Result<T, BranchDenial>) -> String {
    match answer {
        Ok(answer) => format!("{answer:?}\n"),
        Err(denial) => {
            let summary = denial.user_summary();
            let rendered = (summary.category(), summary.user_message(), summary.code());
            format!("refused {rendered:?}\n")
        }
    }
}

#[test]
fn an_auditor_is_shown_alike_two_ledgers_that_differ_only_in_an_account_it_cannot_view() {
    paired("s8-auditor", |[alike, other]| {
        let seen = told(alike, AUDITOR);
        assert_eq!(
            seen,
            told(other, AUDITOR),
            "the auditor is told the same of both"
        );
        assert!(
            seen.contains("AccountingRevision"),
            "it is shown the account it views: {seen}"
        );
        assert!(
            seen.contains("refused"),
            "and refused the whole diff, as it reads no branch: {seen}"
        );
        // A teller reads the whole ledger, so the neighbour's debit shows.
        assert_ne!(told(alike, TELLER), told(other, TELLER));
    });
}

#[test]
fn a_principal_without_branch_authority_is_refused_alike_whatever_the_branches_hold() {
    paired("s8-refusal", |[alike, other]| {
        for who in [STRANGER, OWNER, NEIGHBOUR] {
            let refused = told(alike, who);
            assert_eq!(refused, told(other, who), "principal {who} learns nothing");
            assert_eq!(refused.matches("refused").count(), 6, "{refused}");
        }
        // Proposing or merging is refused before anything of either branch is read.
        let proposals = [alike, other].map(|ledger| {
            let stranger = ledger.principal(STRANGER);
            let session = ledger.bank.branch_session(&stranger).unwrap();
            let main = session.branch();
            let at = ledger.revision(main);
            let draft = ledger.branch("draft");
            let key = BranchRequestKey::new("probe").unwrap();
            let refused = session.branches().propose_merge(main, at, draft, key);
            shown(refused.map(|_| ()))
        });
        assert_eq!(proposals[0], proposals[1]);
        assert!(proposals[0].starts_with("refused"), "{}", proposals[0]);
    });
}
