use std::{sync::Arc, time::Duration};

use bank_domain::schema::{
    NotifyEstateDeath, OpenEstateCase, VerifyDeathNotice, RAIL_COMPLETION_PRINCIPAL,
};
use bank_server::{
    mutations, BankIdentityRuntime, BankIdentityRuntimeBuildError, BankMutationControls,
    BankPrincipalSeed, BankWorldSeedDenial,
};
use worth_query_bank_testkit_server::facade::estate_operations::open_estate_case::{
    assert_case_posture,
    fixture::{pending_case_with_notification_grant, DECEASED},
    EstateCaseStatus,
};
use worth_query_host::facade::{
    application_entry::{
        WorthQueryApplicationRequestMutationDenialKind, WorthQuerySourceOnlyAdvance,
    },
    primary_graph::WorthQueryInboundReceiptPosture,
    runtime::time::ControlledTime,
};

use worth_query_bank_testkit_server::facade::estate_operations::phase8_safe_retry_completed::{
    deliver_completion, install_completion_source,
};

use super::{request_scope, BankIdempotencyKey, DeathNoticeStatus};

#[test]
fn inbound_completion_verifies_notice_once_and_unlocks_estate_opening() {
    let time = Arc::new(ControlledTime::at_unix_secs(1_700_000_000));
    let fixture = pending_case_with_notification_grant("estate-rail-verification", time.clone());
    let bank = &fixture.world.runtime;
    let specialist = fixture.authenticate_specialist();
    let scope = request_scope();
    let request = bank.request(&specialist, &scope);
    let controls =
        |key| BankMutationControls::new(scope.clone(), BankIdempotencyKey::new(key).unwrap());

    let notification = bank
        .mutate(mutations::notify_estate_death(NotifyEstateDeath::new(
            fixture.estate,
            fixture.notice,
            DECEASED,
        )))
        .as_principal(&specialist)
        .controls(controls("notify"))
        .retain_operation()
        .unwrap();
    let WorthQuerySourceOnlyAdvance::Completed(notification) = notification.advance(&request)
    else {
        panic!("NotifyDeath must commit its outbox");
    };
    let notification = bank_server::BankClosedSourceCompletion::from_query(
        notification
            .close_with_evidence(&request)
            .unwrap_or_else(|(_, cause)| panic!("{cause:?}")),
    );
    let receipt = notification
        .live_receipt()
        .expect("NotifyDeath must publish a new receipt");
    assert_case_posture(
        &fixture,
        EstateCaseStatus::PendingOpening,
        DeathNoticeStatus::NotificationRequested,
    );
    let denied = request
        .advanced()
        .mutate(VerifyDeathNotice::new(fixture.notice))
        .assess_current_authorization()
        .expect_err("an estate specialist cannot act as the rail verifier");
    assert!(
        matches!(
            denied.kind(),
            WorthQueryApplicationRequestMutationDenialKind::Authorization(_)
        ),
        "expected the rail capability to refuse the specialist: {denied:?}"
    );
    assert!(matches!(
        BankIdentityRuntime::install([BankPrincipalSeed::enabled(
            RAIL_COMPLETION_PRINCIPAL,
            specialist.external_identity().clone(),
        )]),
        Err(BankIdentityRuntimeBuildError::WorldSeed(
            BankWorldSeedDenial::ReservedRailPrincipal
        ))
    ));

    let route = install_completion_source(bank, receipt);
    for expected in [
        WorthQueryInboundReceiptPosture::Performed,
        WorthQueryInboundReceiptPosture::AlreadyCompleted,
    ] {
        assert_eq!(deliver_completion(bank, &route), expected);
        assert_case_posture(
            &fixture,
            EstateCaseStatus::PendingOpening,
            DeathNoticeStatus::Verified,
        );
    }

    let opening = bank
        .mutate(mutations::open_estate_case(
            OpenEstateCase::try_from(fixture.action(fixture.notice)).unwrap(),
        ))
        .as_principal(&specialist)
        .controls(controls("open"))
        .retain_operation()
        .unwrap();
    let WorthQuerySourceOnlyAdvance::Completed(opening) = opening.advance(&request) else {
        panic!("the verified notice must allow OpenEstateCase to commit");
    };
    opening
        .close_with_evidence(&request)
        .unwrap_or_else(|(_, cause)| panic!("{cause:?}"));
    assert_case_posture(
        &fixture,
        EstateCaseStatus::Open,
        DeathNoticeStatus::Verified,
    );

    assert_monotone_eviction(bank, &route, &scope, &time);
}

fn assert_monotone_eviction(
    bank: &bank_server::BankIdentityRuntime,
    route: &bank_server::BankEstateRailCompletionRoute,
    scope: &worth_query_host::facade::admission::authenticated_principal::WorthQueryRequestScope,
    time: &ControlledTime,
) {
    let wake = bank
        .next_estate_rail_completion_wake(route)
        .expect("terminal replay deadline");
    time.step_wall_back(Duration::from_secs(3600));
    assert!(!wake.is_elapsed());
    assert_eq!(
        bank.maintain_estate_rail_completion(route, scope)
            .unwrap()
            .reclaimed(),
        0
    );
    time.advance(Duration::from_secs(120));
    assert!(
        wake.is_elapsed(),
        "monotonic expiry survives a wall-clock rollback"
    );
    assert_eq!(
        bank.maintain_estate_rail_completion(route, scope)
            .unwrap()
            .reclaimed(),
        1
    );
    assert!(bank.next_estate_rail_completion_wake(route).is_none());
}
