//! A ledger's postings on two branches merge as their sum, and a revert of a
//! posting that sent nothing outside the Bank gives its money back.
use std::collections::BTreeSet;

use bank_server::BankReadControls;
use worth_query_bank_testkit_server::facade::support::request_scope;
use worth_query_host::facade::branches::{
    CherryPickParent, ConflictKind, ConflictSubject, MergeOutcome, PatchOutcome, PreviewOutcome,
    RefSpec, ViolatedRule,
};
use worth_query_host::facade::primary_graph::WorthQueryApplicationQueryResumeControls;
use worth_query_host::facade::product::WorthQueryProductBranch as Branch;

use super::ledger::*;

/// The supervisor previews merging `from` into `into` and merges what it saw.
fn merged(ledger: &Ledger, into: Branch, from: Branch) -> MergeOutcome {
    let supervisor = ledger.principal(SUPERVISOR);
    let session = ledger.bank.branch_session(&supervisor).unwrap();
    let branches = session.branches();
    let preview = match branches.preview_merge(into, from).unwrap() {
        PreviewOutcome::Preview(preview) => preview,
        other => panic!("the preview decides: {other:?}"),
    };
    match preview.review() {
        Some(review) => branches.merge(into, from, &review).unwrap(),
        None => MergeOutcome::Conflicted(preview),
    }
}

#[test]
fn debits_on_two_branches_within_the_balance_merge_into_their_sum() {
    on_each_medium("debits-within", |ledger| {
        let draft = ledger.cut("draft");
        let owner = ledger.owner_account;
        assert_eq!(
            ledger.withdraw(owner, 2_000, "on-draft", Some(draft)),
            Posted::Committed
        );
        assert_eq!(
            ledger.withdraw(owner, 3_000, "on-main", None),
            Posted::Committed
        );
        let ledger = ledger.reopened();
        let (main, draft) = (ledger.main(), ledger.branch("draft"));
        let outcome = merged(&ledger, main, draft);
        assert!(
            matches!(outcome, MergeOutcome::Merged { .. }),
            "{outcome:?}"
        );
        assert_eq!(ledger.balance(OWNER, owner), OPENING - 5_000);
        // The merged revision counts both postings, so the next debit's own
        // balance check reads all of them.
        assert_eq!(
            ledger.withdraw(owner, 5_000, "after", None),
            Posted::Committed
        );
        let more = ledger.withdraw(owner, 1, "overdrawn", None);
        assert!(
            matches!(&more, Posted::Refused(cause) if cause.contains("InsufficientFunds")),
            "{more:?}"
        );
        let ledger = ledger.reopened();
        assert_eq!(ledger.balance(OWNER, owner), 0);

        // Account activity exposes a deterministic, duplicate-free, strictly
        // ordered chronology across the merged concurrent debits (one-shot and
        // single-entry continuation pagination alike) after Directory reopen.
        let owner_principal = ledger.principal(OWNER);
        let one_shot = ledger
            .bank
            .account_activity(owner)
            .as_principal(&owner_principal)
            .execute(BankReadControls::current(request_scope(), 16).unwrap())
            .expect("owner reads merged account activity");
        let [row] = one_shot.rows() else {
            panic!("one account row: {:?}", one_shot.rows());
        };
        let entries = row.entries();
        assert_eq!(entries.len(), 4, "opening + 2 merged debits + final debit");
        let unique_postings = entries
            .iter()
            .map(|entry| entry.posting())
            .collect::<BTreeSet<_>>();
        assert_eq!(
            unique_postings.len(),
            entries.len(),
            "merged activity has no duplicate postings"
        );
        assert!(
            entries
                .windows(2)
                .all(|pair| pair[0].chronology_key() < pair[1].chronology_key()),
            "merged activity is strictly ordered by canonical chronology key: {entries:?}"
        );

        let mut paged = Vec::new();
        let mut page = ledger
            .bank
            .account_activity(owner)
            .as_principal(&owner_principal)
            .page(BankReadControls::current(request_scope(), 1).unwrap())
            .expect("owner opens paginated account activity");
        loop {
            let (published, continuation) = page.into_parts();
            paged.extend_from_slice(published.rows()[0].entries());
            let Some(continuation) = continuation else {
                break;
            };
            let scope = request_scope();
            let controls = WorthQueryApplicationQueryResumeControls::new(
                std::num::NonZeroUsize::new(1).unwrap(),
                &scope,
            );
            page = ledger
                .bank
                .account_activity(owner)
                .as_principal(&owner_principal)
                .resume(continuation, controls)
                .expect("owner resumes across tied merged sequence");
        }
        assert_eq!(
            paged, entries,
            "pagination across concurrent merged debits matches one-shot with no skips or duplicates"
        );
    });
}

#[test]
fn debits_on_two_branches_that_would_overdraw_refuse_and_leave_the_head() {
    on_each_medium("debits-over", |ledger| {
        let draft = ledger.cut("draft");
        let owner = ledger.owner_account;
        assert_eq!(
            ledger.withdraw(owner, 6_000, "on-draft", Some(draft)),
            Posted::Committed
        );
        assert_eq!(
            ledger.withdraw(owner, 6_000, "on-main", None),
            Posted::Committed
        );
        let ledger = ledger.reopened();
        let (main, draft) = (ledger.main(), ledger.branch("draft"));
        let at = ledger.revision(main);
        let MergeOutcome::Conflicted(preview) = merged(&ledger, main, draft) else {
            panic!("an overdrawn account is a conflict");
        };
        let [conflict] = preview.conflicts() else {
            panic!("one overdraft rule is broken: {:?}", preview.conflicts());
        };
        assert_eq!(conflict.kind(), ConflictKind::PostMergeInvariant);
        assert_eq!(conflict.subject().code(), "invariant");
        assert!(matches!(
            conflict.subject(),
            ConflictSubject::Invariant { rule: ViolatedRule::Declared(rule) }
                if format!("{rule:?}").contains("BankNonNegativeBalance")
        ));
        assert_eq!(ledger.revision(main), at, "nothing moved");
        assert_eq!(ledger.balance(OWNER, owner), OPENING - 6_000);
        let ledger = ledger.reopened();
        assert_eq!(ledger.revision(ledger.main()), at, "still untouched");
        assert_eq!(ledger.balance(OWNER, owner), OPENING - 6_000);
    });
}

#[test]
fn a_reverted_debit_that_sent_nothing_out_gives_its_money_back() {
    on_each_medium("revert-debit", |ledger| {
        let owner = ledger.owner_account;
        assert_eq!(
            ledger.withdraw(owner, 1_500, "kept", None),
            Posted::Committed
        );
        assert_eq!(
            ledger.withdraw(owner, 2_500, "mistaken", None),
            Posted::Committed
        );
        let supervisor = ledger.principal(SUPERVISOR);
        let session = ledger.bank.branch_session(&supervisor).unwrap();
        let branches = session.branches();
        let main = session.branch();
        let mistaken = branches.disclose_head(main).unwrap();
        let at = branches.observe(main).unwrap().revision();
        let reverted = branches
            .revert_commit(
                main,
                at,
                &RefSpec::History(mistaken),
                CherryPickParent::Single,
            )
            .expect("an auditor reverts a posting");
        assert!(
            matches!(reverted, PatchOutcome::Applied { .. }),
            "{reverted:?}"
        );
        drop(session);
        let ledger = ledger.reopened();
        assert_eq!(ledger.balance(OWNER, owner), OPENING - 1_500);
        // The revision is the account's posting count again, so its next
        // debit is admitted against the restored balance.
        let rest = ledger.withdraw(owner, OPENING - 1_500, "rest", None);
        assert_eq!(rest, Posted::Committed);
    });
}

#[test]
fn concurrent_reverts_of_the_same_debit_are_refused_before_corrupting_revision() {
    on_each_medium("concurrent-reverts", |ledger| {
        let owner = ledger.owner_account;
        assert_eq!(
            ledger.withdraw(owner, 1_500, "kept", None),
            Posted::Committed
        );
        assert_eq!(
            ledger.withdraw(owner, 2_500, "mistaken", None),
            Posted::Committed
        );
        let supervisor = ledger.principal(SUPERVISOR);
        let session = ledger.bank.branch_session(&supervisor).unwrap();
        let branches = session.branches();
        let main = session.branch();
        let mistaken = branches.disclose_head(main).unwrap();
        let at_before_branch = branches.observe(main).unwrap().revision();
        let other = branches
            .create_branch(main, &named("other-revert"), at_before_branch)
            .expect("cut concurrent revert branch")
            .branch();
        let reverted_main = branches
            .revert_commit(
                main,
                at_before_branch,
                &RefSpec::History(mistaken.clone()),
                CherryPickParent::Single,
            )
            .expect("revert mistaken debit on main");
        assert!(
            matches!(reverted_main, PatchOutcome::Applied { .. }),
            "{reverted_main:?}"
        );
        let other_at = branches.observe(other).unwrap().revision();
        let reverted_other = branches
            .revert_commit(
                other,
                other_at,
                &RefSpec::History(mistaken),
                CherryPickParent::Single,
            )
            .expect("revert same mistaken debit on branch");
        assert!(
            matches!(reverted_other, PatchOutcome::Applied { .. }),
            "{reverted_other:?}"
        );
        drop(session);

        let ledger = ledger.reopened();
        let (main, other) = (ledger.main(), ledger.branch("other-revert"));
        let head_before_merge = ledger.revision(main);
        let outcome = merged(&ledger, main, other);
        let MergeOutcome::Conflicted(preview) = outcome else {
            panic!("concurrent reverts of one debit must refuse before corrupting revision: {outcome:?}");
        };
        let [conflict] = preview.conflicts() else {
            panic!(
                "one revision-integrity rule breaks: {:?}",
                preview.conflicts()
            );
        };
        assert_eq!(conflict.kind(), ConflictKind::PostMergeInvariant);
        assert!(matches!(
            conflict.subject(),
            ConflictSubject::Invariant { rule: ViolatedRule::Declared(rule) }
                if format!("{rule:?}").contains("BankNonNegativeBalance")
        ));
        assert_eq!(
            ledger.revision(main),
            head_before_merge,
            "corrupt merge moved nothing"
        );
        assert_eq!(ledger.balance(OWNER, owner), OPENING - 1_500);

        let ledger = ledger.reopened();
        assert_eq!(ledger.balance(OWNER, owner), OPENING - 1_500);
        // Because the corrupt double-decrement was refused, revision still matches
        // posting count and the next solvent withdrawal succeeds cleanly.
        assert_eq!(
            ledger.withdraw(owner, 1_000, "after-refused-double-revert", None),
            Posted::Committed
        );
        assert_eq!(ledger.balance(OWNER, owner), OPENING - 2_500);
    });
}

#[test]
fn a_journal_reversed_on_two_branches_refuses_to_merge_and_leaves_the_ledger() {
    on_each_medium("double-reversal", |ledger| {
        let owner = ledger.owner_account;
        let journal = ledger.withdrawn(owner, 3_000, "withdrawn");
        let (main, draft, single) = (ledger.main(), ledger.cut("draft"), ledger.cut("single"));
        assert_eq!(
            ledger.reverse(journal, "on-single", Some(single)),
            Posted::Committed
        );
        assert_eq!(
            ledger.reverse(journal, "on-draft", Some(draft)),
            Posted::Committed
        );
        let ledger = ledger.reopened();
        let (main, draft, single) = if ledger.is_durable() {
            (
                ledger.main(),
                ledger.branch("draft"),
                ledger.branch("single"),
            )
        } else {
            (main, draft, single)
        };
        // One reversal merges: the money comes back once.
        let once = merged(&ledger, main, single);
        assert!(matches!(once, MergeOutcome::Merged { .. }), "{once:?}");
        assert_eq!(ledger.balance(OWNER, owner), OPENING);
        let at = ledger.revision(main);
        let MergeOutcome::Conflicted(preview) = merged(&ledger, main, draft) else {
            panic!("a second reversal of one journal is a conflict");
        };
        let [conflict] = preview.conflicts() else {
            panic!("one rule is broken: {:?}", preview.conflicts());
        };
        assert_eq!(conflict.kind(), ConflictKind::PostMergeInvariant);
        assert!(matches!(
            conflict.subject(),
            ConflictSubject::Invariant { rule: ViolatedRule::Declared(rule) }
                if format!("{rule:?}").contains("BankSingleReversal")
        ));
        assert_eq!(ledger.revision(main), at, "nothing moved");
        assert_eq!(
            ledger.balance(OWNER, owner),
            OPENING,
            "and nobody is refunded twice"
        );
    });
}
