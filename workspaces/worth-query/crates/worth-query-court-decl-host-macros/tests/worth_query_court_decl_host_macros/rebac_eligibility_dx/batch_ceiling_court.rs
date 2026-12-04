//! Batch scope eligibility and list scoping inside a fork answer exactly what
//! a point eligibility check on each scope answers under the fork's ceiling:
//! a fork-only grant, a forker without the authority, a principal the live
//! Home does not have (refused alike before any scope), and an ability scoped
//! to the principal itself.
use std::num::NonZeroUsize;

use worth_query_host::facade::eligibility::{
    WorthQueryAbilityEligibility as Verdict, WorthQueryEligibilityQuestion,
    WorthQueryScopeEligibilityQuestion,
};
use worth_query_host::facade::forks::{ForkPrincipalPolicy, ForkSpec};

use super::access::ApproverSelfService;
use super::program::{identity, open};
use super::*;

fn approve_scopes() -> WorthQueryScopeEligibilityQuestion<
    QmsSchema,
    Qms,
    Approve,
    <DocumentRow as worth_query_decl::facade::application_schema::fragment::RecordColumnMember<
        { worth_query_decl::facade::application_schema::fragment::column_member("document_id") },
    >>::Selector,
> {
    WorthQueryScopeEligibilityQuestion::new(Qms, Approve::reference(), DocumentRow::COL.document_id)
}

fn self_service_scopes() -> WorthQueryScopeEligibilityQuestion<
    QmsSchema,
    Qms,
    ApproverSelfService,
    <OperatorRow as worth_query_decl::facade::application_schema::fragment::RecordColumnMember<
        { worth_query_decl::facade::application_schema::fragment::column_member("operator_id") },
    >>::Selector,
> {
    WorthQueryScopeEligibilityQuestion::new(
        Qms,
        ApproverSelfService::reference(),
        OperatorRow::COL.operator_id,
    )
}

/// The batch verdict for every document equals the point verdict on it.
fn documents_agree(session: &Session<'_>, documents: &[&str]) -> Vec<Verdict> {
    let candidates: Vec<String> = documents.iter().map(|d| (*d).to_owned()).collect();
    let batch = session
        .eligible_scopes(&approve_scopes(), &candidates)
        .expect("batch eligibility is answered");
    candidates
        .iter()
        .map(|document| {
            let point = verdict(session, document);
            assert_eq!(batch.verdict(document), Some(point), "{document}");
            point
        })
        .collect()
}

/// The batch verdict for every operator record equals the point verdict.
fn operators_agree(session: &Session<'_>, operators: &[u64]) -> Vec<Verdict> {
    let batch = session
        .eligible_scopes(&self_service_scopes(), operators)
        .expect("batch self-service eligibility is answered");
    operators
        .iter()
        .map(|operator| {
            let question = WorthQueryEligibilityQuestion::new(
                Qms,
                ApproverSelfService::reference(),
                OperatorRow::COL.operator_id,
                *operator,
            );
            let point = session
                .eligibility(&question)
                .expect("point self-service eligibility is answered");
            assert_eq!(batch.verdict(operator), Some(point), "operator {operator}");
            point
        })
        .collect()
}

#[test]
fn batch_verdicts_in_a_fork_equal_point_verdicts_under_its_ceiling() {
    let path = temp_home_path("batch-ceiling-agreement");
    let clock = WorthQueryAdmissionClock::system();
    let home = open(&path, &clock);
    let admin = session(&home, &clock, "admin");
    assign(&admin, "admin-approves-d1", 1, "approver", "D1");
    assign(&admin, "admin-approves-d2", 1, "approver", "D2");
    let fork = admin
        .branches()
        .fork_environment(
            ForkSpec::sandbox("agreement").principals(ForkPrincipalPolicy::ImpersonateInSandbox),
        )
        .expect("admin forks");
    let forker = program::principal(&home, &clock, "admin");
    let scope = admin.fresh_scope();
    let in_fork_admin = fork
        .session(&forker, &scope)
        .expect("admin acts in its fork");
    in_fork_admin
        .run(accounts::OnboardPrincipal {
            directory: SITE.to_owned(),
            identity: identity("frank"),
            principal: 10,
        })
        .expect("frank joins inside the fork only");
    assign(&in_fork_admin, "fork-frank-d1", 10, "approver", "D1");
    let in_fork = |subject: &str| {
        let principal = fork
            .impersonate(&forker, identity(subject), &scope)
            .expect("the forker impersonates");
        fork.session(&principal, &scope)
            .expect("an impersonated session")
    };
    let alice = in_fork("alice");
    let frank = in_fork("frank");
    let (alice_id, admin_id, bob_id) = (2, 1, 3);

    assert_eq!(
        documents_agree(&alice, &["D1", "D2"]),
        [Verdict::Eligible, Verdict::Denied]
    );
    // Frank holds approver on D1 in the fork, but the live Home has no frank:
    // batch and point refuse him identically, before any scope is judged.
    let batch = frank
        .eligible_scopes(&approve_scopes(), &["D1".to_owned()])
        .expect_err("frank is outside the fork's ceiling");
    let point = frank
        .eligibility(&approve("D1"))
        .expect_err("frank is outside the fork's ceiling");
    assert_eq!(format!("{batch:?}"), format!("{point:?}"));
    // Alice acts on her own record: the forker is judged on its own record.
    assert_eq!(
        operators_agree(&alice, &[alice_id, admin_id, bob_id]),
        [Verdict::Eligible, Verdict::Denied, Verdict::Denied]
    );

    // The forker loses D1 in the live Home: nobody in the fork keeps it.
    revoke(&admin, "admin-approves-d1");
    assert_eq!(
        documents_agree(&alice, &["D1", "D2"]),
        [Verdict::Denied, Verdict::Denied]
    );
    assert_eq!(operators_agree(&alice, &[alice_id]), [Verdict::Eligible]);
    // The forker holds no approver role at all: its own record is out of reach.
    revoke(&admin, "admin-approves-d2");
    assert_eq!(operators_agree(&alice, &[alice_id]), [Verdict::Denied]);
}

#[test]
fn fork_ceiling_intersects_eligible_and_accessible_scopes() {
    let path = temp_home_path("batch-fork-ceiling");
    let clock = WorthQueryAdmissionClock::system();
    let home = open(&path, &clock);
    let admin = session(&home, &clock, "admin");
    assign(&admin, "admin-approves-d1", 1, "approver", "D1");
    assign(&admin, "admin-approves-d2", 1, "approver", "D2");
    let fork = admin
        .branches()
        .fork_environment(
            ForkSpec::sandbox("batch-drill").principals(ForkPrincipalPolicy::ImpersonateInSandbox),
        )
        .expect("admin forks");
    let admin_principal = program::principal(&home, &clock, "admin");
    let scope = admin.fresh_scope();
    let in_fork_admin = fork
        .session(&admin_principal, &scope)
        .expect("admin session in fork");
    // Grant alice D2 inside the fork — fork ceiling must withhold D2.
    assign(&in_fork_admin, "fork-alice-d2", 2, "approver", "D2");

    let alice_in_fork_principal = fork
        .impersonate(&admin_principal, program::identity("alice"), &scope)
        .expect("admin impersonates alice");
    let alice_in_fork = fork
        .session(&alice_in_fork_principal, &scope)
        .expect("alice session in fork");
    let width = NonZeroUsize::new(10).unwrap();
    let page = alice_in_fork
        .accessible_scopes(&approve_scopes(), width, None)
        .expect("fork accessible_scopes");
    assert_eq!(
        page.scopes(),
        &["D1".to_owned()],
        "fork-only grant on D2 must be withheld by fork ceiling"
    );
    let batch = alice_in_fork
        .eligible_scopes(&approve_scopes(), &["D1".to_owned(), "D2".to_owned()])
        .expect("fork eligible_scopes");
    assert_eq!(batch.verdict(&"D1".to_owned()), Some(Verdict::Eligible));
    assert_eq!(batch.verdict(&"D2".to_owned()), Some(Verdict::Denied));

    // Revoking alice's D1 grant in live production immediately lowers her inside the fork.
    revoke(&admin, "alice-approves-d1");
    let after_live_revoke = alice_in_fork
        .accessible_scopes(&approve_scopes(), width, None)
        .expect("fork accessible_scopes after live revoke");
    assert!(after_live_revoke.scopes().is_empty());
    assert!(after_live_revoke.short_circuited_empty());
}
