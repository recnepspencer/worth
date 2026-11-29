use std::time::Duration;
use worth_query_host::facade::primary_graph::WorthQueryOperationAuthorizationRefusalKind as AuthorizationRefusal;

use bank_domain::{
    estate::{
        BankDisclosure, EmergencyAccessId, EstateAction, EstateDisbursement, EstatePosting,
        EstateWorkflowStage, RestrictedBankField,
    },
    model::{Money, SignedMoney},
    schema::{DisburseEstateCapability, DisburseEstateOperation},
};
use worth_query_host::facade::primary_graph::WorthQueryOperationAuthorizationDenialKind;

use super::{
    fixture::{
        emergency_request_world, emergency_request_world_at,
        emergency_request_world_with_alternate_bound, request_scope, GrantSpec, ACCOUNT,
        ALTERNATE_EMERGENCY_BOUND_GRANT, APPROVER, ESTATE, GRANT, OTHER_ACCOUNT,
    },
    lifecycle_journey::{
        approve_elevation, request_elevation, ElevationApprovalSpec, ElevationRequestSpec,
    },
};
use crate::{queries, BankApplicationQueryDenial, BankReadControls};

#[test]
fn real_approved_elevation_expires_at_the_installed_time_boundary() {
    let authorization_time = std::sync::Arc::new(
        worth_query_host::facade::runtime::time::ControlledTime::at_unix_secs(100),
    );
    let fixture = emergency_request_world_at(
        "estate-emergency-expired-publication",
        GrantSpec::emergency_view(),
        EstateWorkflowStage::Administration,
        authorization_time.clone(),
    );
    let requester = fixture.authenticate();
    let approver = fixture.authenticate_approver();
    let approved = approve_two_second_account_details_elevation(&fixture, &requester, &approver);
    let query =
        queries::estate_emergency_account_details(ESTATE, EmergencyAccessId::new(391).unwrap());

    authorization_time.set_wall_unix_nanos((101) * 1_000_000_000);
    let current = fixture
        .runtime
        .query(query)
        .as_principal(&requester)
        .controls(controls())
        .execute_with_approved_elevation(&approved)
        .expect("the real approved elevation must disclose before expiry");
    assert!(matches!(
        current.rows()[0].account(),
        BankDisclosure::Disclosed(_)
    ));

    authorization_time.set_wall_unix_nanos((102) * 1_000_000_000);
    let denial = match fixture
        .runtime
        .query(query)
        .as_principal(&requester)
        .controls(controls())
        .execute_with_approved_elevation(&approved)
    {
        Ok(_) => panic!("the exact expiry boundary must not disclose account details"),
        Err(BankApplicationQueryDenial::CapabilityAdmission(denial)) => denial,
        Err(denial) => panic!("expiry must fail during capability admission: {denial:?}"),
    };
    assert_eq!(
        denial.kind(),
        crate::WorthQueryOperationAuthorizationDenialKind::Refused(worth_query_host::facade::primary_graph::WorthQueryOperationAuthorizationRefusalKind::ElevationExpired)
    );
    assert!(denial.contributing_cause_count() > 0);
}

fn approve_two_second_account_details_elevation(
    fixture: &super::fixture::CapabilityFixture,
    requester: &crate::BankAuthenticatedPrincipal,
    approver: &crate::BankAuthenticatedPrincipal,
) -> crate::BankApprovedEstateElevation {
    let requested = request_elevation(
        fixture,
        requester,
        ElevationRequestSpec {
            grant: GRANT,
            access: 391,
            review: 392,
            idempotency: 121,
            field: RestrictedBankField::AccountDetails,
            duration: Duration::from_secs(2),
        },
    );
    approve_elevation(
        fixture,
        approver,
        requested,
        ElevationApprovalSpec {
            access: 391,
            idempotency: 123,
        },
    )
}

#[test]
fn approved_different_field_cannot_open_account_details() {
    let fixture = emergency_request_world_with_alternate_bound(
        "estate-emergency-field-substitution",
        GrantSpec::emergency_view_for(RestrictedBankField::BeneficiaryIdentity),
        GrantSpec::emergency_view(),
        EstateWorkflowStage::Administration,
    );
    let requester = fixture.authenticate();
    let approver = fixture.authenticate_approver();
    let wrong_requested = request_elevation(
        &fixture,
        &requester,
        ElevationRequestSpec {
            grant: GRANT,
            access: 371,
            review: 372,
            idempotency: 101,
            field: RestrictedBankField::BeneficiaryIdentity,
            duration: Duration::from_secs(300),
        },
    );
    let wrong_approved = approve_elevation(
        &fixture,
        &approver,
        wrong_requested,
        ElevationApprovalSpec {
            access: 371,
            idempotency: 103,
        },
    );
    let account_access = EmergencyAccessId::new(373).unwrap();
    let account_requested = request_elevation(
        &fixture,
        &requester,
        ElevationRequestSpec {
            grant: ALTERNATE_EMERGENCY_BOUND_GRANT,
            access: 373,
            review: 374,
            idempotency: 105,
            field: RestrictedBankField::AccountDetails,
            duration: Duration::from_secs(300),
        },
    );
    let _account_approved = approve_elevation(
        &fixture,
        &approver,
        account_requested,
        ElevationApprovalSpec {
            access: 373,
            idempotency: 107,
        },
    );

    let denial = match fixture
        .runtime
        .query(queries::estate_emergency_account_details(
            ESTATE,
            account_access,
        ))
        .as_principal(&requester)
        .controls(controls())
        .execute_with_approved_elevation(&wrong_approved)
    {
        Ok(_) => panic!("a different approved field must not disclose account details"),
        Err(denial) => denial,
    };
    let BankApplicationQueryDenial::CapabilityAdmission(denial) = denial else {
        panic!("field substitution must fail during capability admission: {denial:?}");
    };
    assert_eq!(
        denial.kind(),
        crate::WorthQueryOperationAuthorizationDenialKind::Refused(worth_query_host::facade::primary_graph::WorthQueryOperationAuthorizationRefusalKind::ElevationApprovalRejected)
    );
    assert!(denial.contributing_cause_count() > 0);
}

#[test]
fn real_approved_elevation_cannot_enter_the_bank_disbursement_operation() {
    let fixture = emergency_request_world(
        "estate-emergency-disbursement-escalation",
        GrantSpec::emergency_view(),
        EstateWorkflowStage::Administration,
    );
    let requester = fixture.authenticate();
    let approver = fixture.authenticate_approver();
    let requested = request_elevation(
        &fixture,
        &requester,
        ElevationRequestSpec {
            grant: GRANT,
            access: 381,
            review: 382,
            idempotency: 111,
            field: RestrictedBankField::AccountDetails,
            duration: Duration::from_secs(300),
        },
    );
    let approved = approve_elevation(
        &fixture,
        &approver,
        requested,
        ElevationApprovalSpec {
            access: 381,
            idempotency: 113,
        },
    );
    let capability = fixture
        .runtime
        .application_runtime()
        .installed_schema()
        .capability(
            DisburseEstateCapability::reference(),
            DisburseEstateOperation::reference(),
        )
        .unwrap();
    let action = disbursement_action();

    let denial =
        crate::test_host_policy::with_phase(fixture.runtime.application_runtime(), |phase| {
            fixture
                .runtime
                .select_current_product(phase)
                .unwrap()
                .admit_approved_elevation_access(
                    phase,
                    approved.query(),
                    requester.query(),
                    &capability,
                    action,
                    &request_scope(),
                )
        })
        .err()
        .expect("DisburseEstate does not admit approved-elevation authority");
    assert_eq!(
        denial.kind(),
        WorthQueryOperationAuthorizationDenialKind::Refused(
            AuthorizationRefusal::ElevationNotApplicable
        )
    );
    let ordinary = {
        let source_actor = &requester;
        let source_scope = &request_scope();
        let source_key =
            &bank_domain::proposals::BankIdempotencyKey::new("elevated-disbursement-denied")
                .unwrap();
        let source_intent = bank_domain::schema::DisburseEstate::try_from(action)
            .expect("typed estate command preserves the exact variant");
        let source_request = fixture.runtime.request(source_actor, source_scope);
        let source_operation = fixture
            .runtime
            .mutate(crate::mutations::disburse_estate(source_intent))
            .as_principal(source_actor)
            .controls(crate::BankMutationControls::new(
                (*source_scope).clone(),
                (*source_key).clone(),
            ))
            .retain_operation()
            .unwrap_or_else(|cause| panic!("exact declared estate construction: {cause:?}"));
        source_operation.advance(&source_request)
    };
    let worth_query_host::facade::application_entry::WorthQuerySourceOnlyAdvance::Refused { operation: _ordinary_source, denial: worth_query_host::facade::application_entry::WorthQuerySourceOnlyDenial::Mutation(worth_query_host::facade::application_entry::WorthQueryApplicationRequestMutationDenial::Authorization(_)) } = ordinary else { panic!("approved elevation cannot substitute ordinary disbursement capability") };
}

fn disbursement_action() -> EstateAction {
    EstateAction::DisburseEstate(EstateDisbursement {
        estate: ESTATE,
        source_account: ACCOUNT,
        destination_account: OTHER_ACCOUNT,
        beneficiary: APPROVER,
        amount: Money::from_minor(250).unwrap(),
        postings: [
            EstatePosting {
                account: ACCOUNT,
                amount: SignedMoney::from_minor(-250),
            },
            EstatePosting {
                account: OTHER_ACCOUNT,
                amount: SignedMoney::from_minor(250),
            },
        ],
    })
}

fn controls() -> BankReadControls {
    BankReadControls::current(request_scope(), 1).unwrap()
}
