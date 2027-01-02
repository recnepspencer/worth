//! Hidden accounts, private rows and inaccessible sources have no
//! observable effect on what a restricted reviewer can disclose.
use super::super::fixture::grant;
use super::super::merge_review_rights::{desks, feature, file, Ticket};
use super::*;
use worth_query_decl::lowering::WorthRow;
use worth_query_decl::ScopeKey;
use worth_query_ops::GateReadiness;
use worth_query_ops::{OpsConflictReviewExt, OpsReadExt, OpsReadinessExt};

#[test]
fn private_rows_do_not_move_the_disclosed_landing_or_step_up_refusal() {
    let observe = |extra_row| {
        let d = desks();
        let source = feature(&d.alice, "feature", &["shared"]);
        if extra_row {
            d.alice.branches().switch(source).unwrap();
            file(&d.alice, ScopeKey::__from_raw_storage(1), "private");
            d.alice.branches().switch(MAIN).unwrap();
        }
        let team = d
            .home
            .govern(|tx| tx.set_principal(b"second", true))
            .unwrap()
            .0;
        let mut extra = ExtraClauses::default().group(RuleId::new(73), team, NonZeroU8::MIN, true);
        extra.require_fresh_auth = true;
        let intent = BranchIntent {
            extra,
            source_pinned: true,
            payload: None,
        };
        let before_pin = d.bob.pin().unwrap();
        let b = d.bob.branches().governed(intent, None);
        let review = b
            .review(worth_query_host::ReviewTarget::Merge(source))
            .unwrap();
        let readiness = d
            .bob
            .branches()
            .approval_readiness(review.proposal().unwrap())
            .unwrap();
        assert!(readiness.details().require_fresh_auth);
        assert_eq!(readiness.details().approvals.len(), 2);
        let landed_tickets = review
            .with_candidate(|p| p.diff_from(&before_pin))
            .unwrap()
            .into_iter()
            .filter(|r| r.row == Ticket::ROW_NAME)
            .count();
        assert_eq!(landed_tickets, 1);
        let refusal = b
            .merge_branch(source, Some(review.digest().unwrap()), None)
            .unwrap_err();
        (
            readiness.details().clone(),
            review.conflicts().len(),
            review.fast_forward(),
            format!("{refusal:?}"),
        )
    };
    assert_eq!(observe(false), observe(true));
}

#[test]
fn hidden_signers_cannot_change_readiness_or_explain_a_missing_proof() {
    let r = Release::new();
    r.home
        .govern(|tx| {
            tx.revoke(
                GrantTarget::Branch(MAIN),
                worth_query_host::grant_named(b"publisher@main"),
            )
        })
        .unwrap();
    let rights = [
        Ability::Read,
        Ability::Write,
        Ability::Merge,
        Ability::Protect,
    ];
    grant(
        &r.home,
        ("limited", r.actor.principal()),
        &rights,
        GrantTarget::Branch(MAIN),
    );
    let observe = || {
        let plan = r.plan();
        let ready = r.actor.branches().approval_readiness(&plan).unwrap();
        assert!(!ready.details().independent_publisher);
        assert!(ready
            .details()
            .approvals
            .iter()
            .all(|(_, p)| p.verdict == GateReadiness::Unknown));
        let error = r.refused(&plan, None);
        assert!(matches!(&error,__e if __e.code() == "AUTHZ_FRESH_AUTH_REFUSED"));
        (ready.details().clone(), format!("{error:?}"))
    };
    let absent = observe();
    r.approved();
    assert_eq!(observe(), absent);
}

#[test]
fn a_source_outside_the_principals_grants_matches_an_absent_branch() {
    let r = Release::new();
    let outsider = r.home.session(principal(&r.home, "late", OWNER)).unwrap();
    let observe = |source| {
        let bogus = r.proof(outsider.principal(), IntentDigest::new([0; 32]));
        let b = outsider.branches().governed(r.intent.clone(), Some(&bogus));
        let review = b
            .review(worth_query_host::ReviewTarget::Merge(source))
            .unwrap_err();
        let refusal = b
            .merge_branch(source, Some(ApprovalDigest::from_bytes([0; 32])), None)
            .unwrap_err();
        (review.kind(), refusal.kind())
    };
    assert_eq!(observe(r.source), observe(BranchId::new(9999)));
}

#[test]
fn hidden_contributor_accounts_refuse_but_private_row_edits_do_not_change_identity() {
    let d = desks();
    let source = feature(&d.alice, "proposal", &["shared"]);
    let independent = || {
        d.auditor
            .branches()
            .review(worth_query_host::ReviewTarget::Merge(source))
            .unwrap()
            .readiness()
            .unwrap()
            .details()
            .independent_publisher
    };
    assert!(independent());
    assert!(
        !d.bob
            .branches()
            .review(worth_query_host::ReviewTarget::Merge(source))
            .unwrap()
            .readiness()
            .unwrap()
            .details()
            .independent_publisher
    );
    d.alice.branches().switch(source).unwrap();
    file(&d.alice, ScopeKey::__from_raw_storage(1), "private");
    assert!(independent());
}

#[test]
fn signing_changes_the_digest_but_preserves_the_exact_review_subject() {
    let r = Release::new();
    let review = r
        .actor
        .branches()
        .ref_transaction()
        .unwrap()
        .review(r.source)
        .unwrap();
    let proposal = review.proposal().unwrap();
    let plan = review.land_with(Sign::simple(r.rows[2], 3)).unwrap();
    assert_eq!(plan.proposal().subject(), proposal.subject());
    assert_ne!(plan.proposal().digest(), proposal.digest());
}

#[test]
fn revoking_source_access_preserves_the_issued_head_but_blocks_review() {
    let r = Release::new();
    let holder = r.home.session(principal(&r.home, "holder", OWNER)).unwrap();
    let target = GrantTarget::Branch(r.source);
    grant(
        &r.home,
        ("enter-source", holder.principal()),
        &[Ability::Enter],
        target,
    );
    let review = |source| {
        holder
            .branches()
            .review(worth_query_host::ReviewTarget::Merge(source))
    };
    let writer = &r.writers[0];
    let old_head = writer.branch_head().unwrap().head();
    let mut held = review(r.source).unwrap();
    let proposal = held.proposal().unwrap().clone();
    change(writer, r.rows[0], 2);
    assert_ne!(writer.branch_head().unwrap().head(), old_head);
    r.home
        .govern(|tx| tx.revoke(target, worth_query_host::grant_named(b"enter-source")))
        .unwrap();

    assert!(matches!(
        proposal.subject(),
        worth_query_host::ApprovalSubject::BranchSource { source_head, .. } if source_head == old_head
    ));
    let absent = review(BranchId::new(9999)).unwrap_err();
    assert_eq!(held.refresh().unwrap_err().kind(), absent.kind());
    assert_eq!(review(r.source).unwrap_err().kind(), absent.kind());
}
