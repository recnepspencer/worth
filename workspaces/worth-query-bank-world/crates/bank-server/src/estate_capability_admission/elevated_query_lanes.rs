use crate::estate_progression::delegation::command_courts::CommandCourtOutcome;
use std::{cell::Cell, time::Duration};

use bank_domain::proposals::BankIdempotencyKey;
use bank_domain::{
    estate::{
        CapabilityGrantId, CapabilityGrantStatus, EmergencyAccessId, EstateAction,
        EstateWorkflowStage, RestrictedBankField,
    },
    queries::EstateGovernanceQuery,
    reads::{EstateCapabilityContext, EstateGovernanceContext},
};
use worth_query_host::facade::publication::domain_computation::WorthQueryPublishedApplicationResult;

use super::{
    fixture::{
        emergency_request_world_with_alternate_bound, request_scope, CapabilityFixture, GrantSpec,
        ALTERNATE_EMERGENCY_BOUND_GRANT, ESTATE, GRANT,
    },
    lifecycle_journey::{
        approve_elevation, request_elevation, ElevationApprovalSpec, ElevationRequestSpec,
    },
};
use crate::{
    queries, BankApplicationQueryDenial, BankApprovedEstateElevation, BankAuthenticatedPrincipal,
    BankReadControls,
};

type GovernanceResult =
    WorthQueryPublishedApplicationResult<EstateGovernanceQuery, EstateGovernanceContext>;

#[test]
fn approved_emergency_historical_and_preview_preserve_one_shot_meaning() {
    let fixture = lane_world("estate-emergency-lane-parity");
    let (requester, approved) = approve(&fixture, 401, 402, 131);
    let request =
        queries::estate_emergency_account_details(ESTATE, EmergencyAccessId::new(401).unwrap());
    let one_shot = fixture
        .runtime
        .query(request)
        .as_principal(&requester)
        .controls(controls())
        .execute_with_approved_elevation(&approved)
        .expect("one-shot establishes the canonical emergency result meaning");
    let historical = fixture
        .runtime
        .query(request)
        .as_principal(&requester)
        .controls(controls())
        .admit_historical_with_approved_elevation(&approved, |phase, admitted| {
            admitted.execute(phase)
        })
        .expect("historical execution should preserve approved one-shot meaning");
    let session = fixture.runtime.open_preview(&request_scope()).unwrap();
    let preview = fixture
        .runtime
        .query(request)
        .as_principal(&requester)
        .controls(controls())
        .admit_preview_with_approved_elevation(&approved, &session, |phase, admitted| {
            admitted.execute(phase)
        })
        .expect("preview execution should preserve approved one-shot meaning");

    assert_eq!(historical.rows(), one_shot.rows());
    assert_eq!(preview.rows(), one_shot.rows());
    assert!(one_shot.receipt().inspect().terminal_resources_released());
    assert!(historical.receipt().inspect().terminal_resources_released());
    assert!(preview.receipt().inspect().terminal_resources_released());
    assert!(session.discard().unwrap().discarded());
    // Each result owns the custody of the sources it disclosed until it drops.
    drop((one_shot, historical, preview));
    assert_resources_released(&fixture);
}

#[test]
fn abandoning_an_admitted_lane_releases_its_scoped_authority() {
    let fixture = lane_world("estate-emergency-abandoned-lanes");
    let (requester, approved) = approve(&fixture, 406, 407, 136);
    let request =
        queries::estate_emergency_account_details(ESTATE, EmergencyAccessId::new(406).unwrap());
    fixture
        .runtime
        .query(request)
        .as_principal(&requester)
        .controls(controls())
        .admit_historical_with_approved_elevation(&approved, |_phase, _admitted| Ok(()))
        .expect("dropping historical authority without execution is lawful");
    assert_resources_released(&fixture);

    let session = fixture.runtime.open_preview(&request_scope()).unwrap();
    fixture
        .runtime
        .query(request)
        .as_principal(&requester)
        .controls(controls())
        .admit_preview_with_approved_elevation(&approved, &session, |_phase, _admitted| Ok(()))
        .expect("dropping preview authority without execution is lawful");
    assert!(session.discard().unwrap().discarded());
    assert_resources_released(&fixture);
}

#[test]
fn historical_denies_if_exact_support_is_revoked_after_admission() {
    let fixture = lane_world("estate-emergency-historical-cutoff");
    let (requester, approved) = approve(&fixture, 411, 412, 141);
    let denial = match fixture
        .runtime
        .query(queries::estate_emergency_account_details(
            ESTATE,
            EmergencyAccessId::new(411).unwrap(),
        ))
        .as_principal(&requester)
        .controls(controls())
        .admit_historical_with_approved_elevation(&approved, |phase, admitted| {
            revoke_exact_support(&fixture, &requester, 145);
            admitted.execute(phase)
        }) {
        Ok(_) => panic!("historical delivery must refresh exact support after admission"),
        Err(denial) => denial,
    };

    let BankApplicationQueryDenial::Execution(denial) = denial else {
        panic!("historical cutoff must occur during selected execution: {denial:?}");
    };
    assert_stale_authorization(denial.kind());
    assert_exact_revoked_alternate_active(&fixture, &requester);
    assert_resources_released(&fixture);
}

#[test]
fn preview_denies_if_exact_support_is_revoked_after_admission() {
    let fixture = lane_world("estate-emergency-preview-cutoff");
    let (requester, approved) = approve(&fixture, 421, 422, 151);
    let session = fixture.runtime.open_preview(&request_scope()).unwrap();
    let denial = match fixture
        .runtime
        .query(queries::estate_emergency_account_details(
            ESTATE,
            EmergencyAccessId::new(421).unwrap(),
        ))
        .as_principal(&requester)
        .controls(controls())
        .admit_preview_with_approved_elevation(&approved, &session, |phase, admitted| {
            revoke_exact_support(&fixture, &requester, 155);
            admitted.execute(phase)
        }) {
        Ok(_) => panic!("preview delivery must refresh exact support after admission"),
        Err(denial) => denial,
    };

    let BankApplicationQueryDenial::Execution(denial) = denial else {
        panic!("preview cutoff must occur during selected execution: {denial:?}");
    };
    assert_stale_authorization(denial.kind());
    assert_exact_revoked_alternate_active(&fixture, &requester);
    assert!(session.discard().unwrap().discarded());
    assert_resources_released(&fixture);
}

#[test]
fn preview_admission_uses_current_support_after_session_open() {
    let fixture = lane_world("estate-emergency-preview-current-support");
    let (requester, approved) = approve(&fixture, 426, 427, 156);
    let session = fixture.runtime.open_preview(&request_scope()).unwrap();
    revoke_exact_support(&fixture, &requester, 159);
    let reached_delivery = Cell::new(false);

    let denial = fixture
        .runtime
        .query(queries::estate_emergency_account_details(
            ESTATE,
            EmergencyAccessId::new(426).unwrap(),
        ))
        .as_principal(&requester)
        .controls(controls())
        .admit_preview_with_approved_elevation(&approved, &session, |_phase, _admitted| {
            reached_delivery.set(true);
            Ok(())
        })
        .expect_err("a revoked exact support must fail before preview delivery");
    assert!(matches!(
        denial,
        BankApplicationQueryDenial::CapabilityAdmission(_)
    ));
    assert!(!reached_delivery.get());
    assert_exact_revoked_alternate_active(&fixture, &requester);
    assert!(session.discard().unwrap().discarded());
    assert_resources_released(&fixture);
}

#[test]
fn historical_admission_uses_current_support_after_approval() {
    let fixture = lane_world("estate-emergency-history-current-support");
    let (requester, approved) = approve(&fixture, 446, 447, 176);
    revoke_exact_support(&fixture, &requester, 179);
    let reached_delivery = Cell::new(false);

    let denial = fixture
        .runtime
        .query(queries::estate_emergency_account_details(
            ESTATE,
            EmergencyAccessId::new(446).unwrap(),
        ))
        .as_principal(&requester)
        .controls(controls())
        .admit_historical_with_approved_elevation(&approved, |_phase, _admitted| {
            reached_delivery.set(true);
            Ok(())
        })
        .expect_err("historical rows must not carry obsolete support authority");
    assert!(matches!(
        denial,
        BankApplicationQueryDenial::CapabilityAdmission(_)
    ));
    assert!(!reached_delivery.get());
    assert_exact_revoked_alternate_active(&fixture, &requester);
    assert_resources_released(&fixture);
}

#[test]
fn elevated_preview_rejects_a_foreign_session() {
    let source = lane_world("estate-emergency-preview-source");
    let session = source.runtime.open_preview(&request_scope()).unwrap();
    let target = lane_world("estate-emergency-preview-target");
    let (requester, approved) = approve(&target, 436, 437, 166);

    let denial = target
        .runtime
        .query(queries::estate_emergency_account_details(
            ESTATE,
            EmergencyAccessId::new(436).unwrap(),
        ))
        .as_principal(&requester)
        .controls(controls())
        .admit_preview_with_approved_elevation(&approved, &session, |_phase, _admitted| Ok(()))
        .expect_err("another runtime's retained product must be refused");
    assert!(matches!(
        denial,
        BankApplicationQueryDenial::ProductSelection(
            worth_query_host::facade::primary_graph::WorthQueryProductBranchAdmissionDenial::Refused(worth_query_host::facade::product::WorthQueryProductBranchAdmissionRefusalKind::ForeignOwner)
        )
    ));
    assert!(session.discard().unwrap().discarded());
    assert_resources_released(&target);
}

fn lane_world(scenario: &str) -> CapabilityFixture {
    emergency_request_world_with_alternate_bound(
        scenario,
        GrantSpec::emergency_view(),
        GrantSpec::emergency_view(),
        EstateWorkflowStage::Administration,
    )
}

fn approve(
    fixture: &CapabilityFixture,
    access: u64,
    review: u64,
    idempotency_seed: u8,
) -> (BankAuthenticatedPrincipal, BankApprovedEstateElevation) {
    let requester = fixture.authenticate();
    let approver = fixture.authenticate_approver();
    let requested = request_elevation(
        fixture,
        &requester,
        ElevationRequestSpec {
            grant: GRANT,
            access,
            review,
            idempotency: idempotency_seed,
            field: RestrictedBankField::AccountDetails,
            duration: Duration::from_secs(300),
        },
    );
    let approved = approve_elevation(
        fixture,
        &approver,
        requested,
        ElevationApprovalSpec {
            access,
            idempotency: idempotency_seed + 2,
        },
    );
    (requester, approved)
}

fn revoke_exact_support(
    fixture: &CapabilityFixture,
    principal: &BankAuthenticatedPrincipal,
    idempotency_seed: u8,
) {
    let runtime = &fixture.runtime;
    // Join the real writer before the admitted read reaches its payload.
    std::thread::scope(|callers| {
        callers
            .spawn(move || {
                let outcome =
                    crate::estate_progression::delegation::command_courts::complete_revocation(
                        runtime,
                        principal,
                        EstateAction::RevokeCapability {
                            estate: ESTATE,
                            grant: GRANT,
                        },
                        &BankIdempotencyKey::new(format!(
                            "elevated-query-support-revocation-{idempotency_seed}"
                        ))
                        .unwrap(),
                        &request_scope(),
                    )
                    .expect("the exact support revocation should execute after query admission");
                assert!(matches!(outcome, CommandCourtOutcome::Committed(_)));
            })
            .join()
            .expect("the concurrent revocation caller completes");
    });
}

fn assert_stale_authorization(kind: crate::WorthQueryApplicationOneShotDenialKind) {
    assert_eq!(
        kind,
        crate::WorthQueryApplicationOneShotDenialKind::Authorization(
            worth_query_host::facade::primary_graph::WorthQueryOperationAuthorizationDenialKind::Refused(worth_query_host::facade::primary_graph::WorthQueryOperationAuthorizationRefusalKind::StaleAuthorization),
        )
    );
}

fn assert_exact_revoked_alternate_active(
    fixture: &CapabilityFixture,
    observer: &BankAuthenticatedPrincipal,
) {
    let observed = governance_readback(fixture, observer);
    assert_eq!(
        capability(&observed, GRANT).status(),
        CapabilityGrantStatus::Revoked
    );
    assert_eq!(
        capability(&observed, ALTERNATE_EMERGENCY_BOUND_GRANT).status(),
        CapabilityGrantStatus::Active,
        "an equivalent current grant must not replace the admitted exact support"
    );
}

fn governance_readback(
    fixture: &CapabilityFixture,
    observer: &BankAuthenticatedPrincipal,
) -> GovernanceResult {
    fixture
        .runtime
        .query(queries::estate_governance_context(ESTATE))
        .as_principal(observer)
        .controls(controls())
        .execute()
        .expect("governance authority should independently observe current grant status")
}

fn capability(result: &GovernanceResult, grant: CapabilityGrantId) -> &EstateCapabilityContext {
    result.rows()[0]
        .capabilities()
        .iter()
        .find(|capability| capability.id() == grant)
        .expect("the exact capability grant should be visible")
}

fn controls() -> BankReadControls {
    BankReadControls::current(request_scope(), 1).unwrap()
}

fn assert_resources_released(fixture: &CapabilityFixture) {
    let application = fixture.runtime.application_runtime();
    assert_eq!(
        application
            .application_query_basis_observer()
            .observe()
            .active(),
        0
    );
}
