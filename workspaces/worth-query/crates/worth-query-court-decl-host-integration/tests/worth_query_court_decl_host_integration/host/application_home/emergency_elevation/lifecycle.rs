//! Request and approve through the installed program's capability transitions.

use super::{fixture, program::Home, Session};
use fixture::{capability::elevated::*, IdentityExecutionSchema as Schema, *};
use std::{convert::Infallible, time::Duration};
use worth_query_decl::facade::application_schema::{
    fragment::{select_field, RecordSelection},
    OperationReads,
};
use worth_query_host::facade::{
    application_entry::WorthQueryApplicationRequestExt,
    primary_graph::{
        WorthQueryApplicationOperationInvariantProjectionReader, WorthQueryApprovedElevation,
        WorthQueryElevationApprovalOutcome, WorthQueryElevationRequestOutcome,
    },
};

pub(super) fn approve(
    home: &Home,
    requester: &Session<'_>,
    approver: &Session<'_>,
) -> WorthQueryApprovedElevation {
    let program = home.runtime();
    let projection = home.retain_invariant_projection_authority();
    let scope = super::scope(home);
    let requester_principal = requester.current_principal();
    let requested = program
        .request(&requester_principal, &scope)
        .on_branch(requester.branch())
        .execute_elevation_request_in_program(
            program,
            IdentityBinding::reference(),
            RequestElevationCapability::reference(),
            RequestCapabilityElevationOperation::reference(),
            input(),
            &1_u64,
            Default::default(),
            &projection,
            |reader, account| {
                reader
                    .require_decision_field(
                        account,
                        select_field::<_, _, _, String, _, _>(
                            ExecutionRecords,
                            Account,
                            AccountPolicy,
                            "AccountLabel",
                        ),
                    )
                    .unwrap();
                Ok::<_, Infallible>(())
            },
        )
        .unwrap();
    let WorthQueryElevationRequestOutcome::Requested(requested) = requested else {
        panic!("the governed request did not commit: {requested:?}");
    };
    let approver_principal = approver.current_principal();
    let approval = program
        .request(&approver_principal, &scope)
        .on_branch(approver.branch())
        .execute_elevation_approval_in_program(
            program,
            IdentityBinding::reference(),
            ApproveElevationCapability::reference(),
            ApproveCapabilityElevationOperation::reference(),
            requested,
            ApproveElevationInput {
                account: "account-1".to_owned(),
                elevation: "elevation-2".to_owned(),
            },
            &2_u64,
            Default::default(),
            &projection,
            |reader, _| {
                lifecycle_facts(reader);
                Ok::<_, Infallible>(())
            },
        )
        .unwrap_or_else(|failure| {
            panic!(
                "the approval command was refused: {:?}",
                failure.into_parts().0
            )
        });
    let WorthQueryElevationApprovalOutcome::Approved(approved) = approval else {
        panic!("the governed approval did not commit: {approval:?}");
    };
    approved
}

fn input() -> RequestElevationInput {
    RequestElevationInput {
        account: "account-1".to_owned(),
        target_account: "account-1".to_owned(),
        grant: "capability-1".to_owned(),
        elevation_key: "elevation-request-2".to_owned(),
        elevation_identity: "elevation-2".to_owned(),
        review_key: "review-request-2".to_owned(),
        review_identity: "review-2".to_owned(),
        reason: "protect-customer".to_owned(),
        duration: Duration::from_secs(5),
        action: CapabilityAction::Touch,
        target_purpose: CapabilityPurpose::AccountMaintenance,
        disclosure: CapabilityDisclosure::AccountActivity,
        amount: 50,
    }
}

pub(super) fn revoke(
    home: &Home,
    closer: &Session<'_>,
    approved: WorthQueryApprovedElevation,
) -> worth_query_host::facade::primary_graph::WorthQueryMandatoryReview {
    use fixture::capability::elevated::close::*;
    use worth_query_host::facade::primary_graph::WorthQueryElevationCloseOutcome;

    let program = home.runtime();
    let projection = home.retain_invariant_projection_authority();
    let scope = super::scope(home);
    let principal = closer.current_principal();
    let outcome = program
        .request(&principal, &scope)
        .on_branch(closer.branch())
        .execute_elevation_close_in_program(
            program,
            IdentityBinding::reference(),
            RevokeElevationCapability::reference(),
            RevokeCapabilityElevationOperation::reference(),
            approved,
            CloseElevationInput {
                account: "account-1".to_owned(),
                elevation: "elevation-2".to_owned(),
            },
            &3_u64,
            Default::default(),
            &projection,
            |reader, _| {
                let elevation = lifecycle_facts(reader);
                reader
                    .require_decision_field(
                        &elevation,
                        select_field::<_, _, _, u64, _, _>(
                            ElevationRecords,
                            CapabilityElevation,
                            CapabilityElevationFacts,
                            "CapabilityElevationClosedAt",
                        ),
                    )
                    .unwrap();
                Ok::<_, Infallible>(())
            },
        )
        .unwrap_or_else(|failure| {
            panic!(
                "the close command was refused: {:?}",
                failure.into_parts().0
            )
        });
    let WorthQueryElevationCloseOutcome::Closed(review) = outcome else {
        panic!("the governed close did not commit: {outcome:?}");
    };
    review
}

fn lifecycle_facts<Operation>(
    reader: &mut WorthQueryApplicationOperationInvariantProjectionReader<'_, '_, Schema, Operation>,
) -> worth_query_host::facade::primary_graph::WorthQueryInvariantEntityIdentity<
    Schema,
    CapabilityElevation,
>
where
    CapabilityElevationRequester: OperationReads<Operation>,
    CapabilityElevationApprover: OperationReads<Operation>,
    CapabilityElevationGrant: OperationReads<Operation>,
    CapabilityElevationResource: OperationReads<Operation>,
    CapabilityElevationReview: OperationReads<Operation>,
    CapabilityReviewResource: OperationReads<Operation>,
    CapabilityReviewer: OperationReads<Operation>,
{
    macro_rules! elevation_field {
        ($name:literal, $value:ty) => {
            select_field::<_, _, _, $value, _, _>(
                ElevationRecords,
                CapabilityElevation,
                CapabilityElevationFacts,
                $name,
            )
        };
    }
    macro_rules! review_field {
        ($name:literal, $value:ty) => {
            select_field::<_, _, _, $value, _, _>(
                ExecutionRecords,
                CapabilityReview,
                CapabilityReviewFacts,
                $name,
            )
        };
    }
    let elevation = reader
        .resolve_entity(
            elevation_field!(
                "CapabilityElevationIdentity",
                <CapabilityElevationIdentity as RecordSelection>::Value
            ),
            "elevation-2".into(),
        )
        .unwrap();
    let review = reader
        .resolve_entity(
            review_field!("CapabilityReviewIdentity", String),
            "review-2".to_owned(),
        )
        .unwrap();
    reader
        .require_decision_field(
            &elevation,
            elevation_field!(
                "CapabilityElevationIdentity",
                <CapabilityElevationIdentity as RecordSelection>::Value
            ),
        )
        .unwrap();
    reader
        .require_decision_field(
            &elevation,
            elevation_field!("CapabilityElevationReason", String),
        )
        .unwrap();
    reader
        .require_decision_field(
            &elevation,
            elevation_field!("CapabilityElevationStatusField", CapabilityElevationStatus),
        )
        .unwrap();
    reader
        .require_decision_field(
            &elevation,
            elevation_field!("CapabilityElevationNotBefore", u64),
        )
        .unwrap();
    reader
        .require_decision_field(
            &elevation,
            elevation_field!("CapabilityElevationNotAfter", u64),
        )
        .unwrap();
    reader
        .require_decision_field(&review, review_field!("CapabilityReviewIdentity", String))
        .unwrap();
    reader
        .require_decision_field(
            &review,
            review_field!("CapabilityReviewKindField", CapabilityReviewKind),
        )
        .unwrap();
    reader
        .require_decision_field(
            &review,
            review_field!("CapabilityReviewStatusField", CapabilityReviewStatus),
        )
        .unwrap();
    reader
        .decision_relations_to(CapabilityElevationRequester::reference(), &elevation)
        .unwrap();
    reader
        .decision_relations_to(CapabilityElevationApprover::reference(), &elevation)
        .unwrap();
    reader
        .decision_relations_from(CapabilityElevationGrant::reference(), &elevation)
        .unwrap();
    reader
        .decision_relations_from(CapabilityElevationResource::reference(), &elevation)
        .unwrap();
    reader
        .decision_relations_from(CapabilityElevationReview::reference(), &elevation)
        .unwrap();
    reader
        .decision_relations_from(CapabilityReviewResource::reference(), &review)
        .unwrap();
    reader
        .decision_relations_to(CapabilityReviewer::reference(), &review)
        .unwrap();
    elevation
}
