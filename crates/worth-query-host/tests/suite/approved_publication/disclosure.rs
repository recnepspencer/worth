//! Hidden accounts, private rows and inaccessible sources have no
//! observable effect on what a restricted reviewer can disclose.
use super::super::fixture::grant;
use super::super::merge_review_rights::{desks, feature, file, Ticket};
use super::*;
use worth_query_decl::ScopeKey;
use worth_query_host::GateReadiness;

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
        let b = d.bob.branches().governed(intent, None);
        let review = b.review(source).unwrap();
        let readiness = d.bob.approval_readiness(review.proposal()).unwrap();
        assert!(readiness.require_fresh_auth);
        assert_eq!(readiness.approvals.len(), 2);
        assert_eq!(review.landed_of::<Ticket>().unwrap().len(), 1);
        let refusal = b
            .merge_branch(source, Some(review.digest()), None)
            .unwrap_err();
        (
            readiness,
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
        let ready = r.actor.approval_readiness(&plan).unwrap();
        assert!(!ready.independent_publisher);
        assert!(ready
            .approvals
            .iter()
            .all(|(_, p)| p.verdict == GateReadiness::Unknown));
        let error = r.refused(&plan, None);
        assert!(
            matches!(&error,Error::Authz(e) if matches!(**e,worth_authz::Error::FreshAuthRefused{..}))
        );
        (ready, format!("{error:?}"))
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
        let review = b.review(source).unwrap_err();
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
            .review(source)
            .unwrap()
            .readiness()
            .independent_publisher
    };
    assert!(independent());
    assert!(
        !d.bob
            .branches()
            .review(source)
            .unwrap()
            .readiness()
            .independent_publisher
    );
    d.alice.branches().switch(source).unwrap();
    file(&d.alice, ScopeKey::__from_raw_storage(1), "private");
    assert!(independent());
}
