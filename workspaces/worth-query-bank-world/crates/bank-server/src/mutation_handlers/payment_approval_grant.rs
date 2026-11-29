use bank_domain::model::BankPrincipalId;
use bank_domain::payments::BusinessPayment;
use bank_domain::schema::{
    AccountRecords, ApprovalRecords, ApprovedBusinessPaymentGrantFacts, PrincipalIdentity,
};
use bank_domain::schema::{
    ApprovedBusinessPaymentGrant, ApprovedBusinessPaymentGrantAction,
    ApprovedBusinessPaymentGrantDelegationLimit, ApprovedBusinessPaymentGrantGrantee,
    ApprovedBusinessPaymentGrantGrantor, ApprovedBusinessPaymentGrantNotAfter,
    ApprovedBusinessPaymentGrantNotBefore, ApprovedBusinessPaymentGrantPurpose,
    ApprovedBusinessPaymentGrantResource, ApprovedBusinessPaymentGrantStatus,
    ApprovedBusinessPaymentGrantWorkflow, BankSchema, Business,
    InitiateBusinessPaymentMutationBinding, PaymentIntent, Principal, PrincipalIdentityField,
};
use worth_query_decl::facade::application_schema::fragment::{select_field, RecordSelection};
use worth_query_host::facade::primary_graph::{
    CandidateWriter, HandlerExecutionDenial, WorthQueryApplicationEntityKey,
};

use crate::graph_bootstrap::payment_workflow_grant_key;

type Writer<'candidate> =
    CandidateWriter<'candidate, BankSchema, InitiateBusinessPaymentMutationBinding>;
type Entity<Kind> =
    worth_query_host::facade::primary_graph::WorthQueryApplicationEffectEntity<BankSchema, Kind>;

/// Authors one grant of a new payment's approval workflow to one approver,
/// with the same facts the graph bootstrap binds for a pending payment.
pub(super) fn author_approval_grant(
    candidate: &mut Writer<'_>,
    payment: &BusinessPayment,
    business: &Entity<Business>,
    created: &Entity<PaymentIntent>,
    initiator: &Entity<Principal>,
    grantee: BankPrincipalId,
) -> Result<(), HandlerExecutionDenial> {
    let grantee_entity = candidate
        .resolve_entity(
            select_field::<_, _, _, <PrincipalIdentityField as RecordSelection>::Value, _, _>(
                AccountRecords,
                Principal,
                PrincipalIdentity,
                "PrincipalIdentityField",
            ),
            grantee,
        )
        .map_err(HandlerExecutionDenial::new)?;
    let key_text = payment_workflow_grant_key(payment.id(), grantee);
    let key = WorthQueryApplicationEntityKey::<BankSchema, ApprovedBusinessPaymentGrant>::new(
        key_text.clone(),
    )
    .map_err(HandlerExecutionDenial::new)?;
    let grant = candidate
        .create_entity_in_context(business, ApprovedBusinessPaymentGrant::reference(), key)
        .map_err(HandlerExecutionDenial::new)?;
    candidate
        .initialize_field(
            &grant,
            select_field::<
                _,
                _,
                _,
                <ApprovedBusinessPaymentGrantAction as RecordSelection>::Value,
                _,
                _,
            >(
                ApprovalRecords,
                ApprovedBusinessPaymentGrant,
                ApprovedBusinessPaymentGrantFacts,
                "ApprovedBusinessPaymentGrantAction",
            ),
            "manage-approved-business-payment-workflow".to_owned(),
        )
        .map_err(HandlerExecutionDenial::new)?;
    candidate
        .initialize_field(
            &grant,
            select_field::<
                _,
                _,
                _,
                <ApprovedBusinessPaymentGrantPurpose as RecordSelection>::Value,
                _,
                _,
            >(
                ApprovalRecords,
                ApprovedBusinessPaymentGrant,
                ApprovedBusinessPaymentGrantFacts,
                "ApprovedBusinessPaymentGrantPurpose",
            ),
            "business-payment-approval".to_owned(),
        )
        .map_err(HandlerExecutionDenial::new)?;
    candidate
        .initialize_field(
            &grant,
            select_field::<
                _,
                _,
                _,
                <ApprovedBusinessPaymentGrantStatus as RecordSelection>::Value,
                _,
                _,
            >(
                ApprovalRecords,
                ApprovedBusinessPaymentGrant,
                ApprovedBusinessPaymentGrantFacts,
                "ApprovedBusinessPaymentGrantStatus",
            ),
            "active".to_owned(),
        )
        .map_err(HandlerExecutionDenial::new)?;
    candidate
        .initialize_field(
            &grant,
            select_field::<
                _,
                _,
                _,
                <ApprovedBusinessPaymentGrantWorkflow as RecordSelection>::Value,
                _,
                _,
            >(
                ApprovalRecords,
                ApprovedBusinessPaymentGrant,
                ApprovedBusinessPaymentGrantFacts,
                "ApprovedBusinessPaymentGrantWorkflow",
            ),
            payment.id(),
        )
        .map_err(HandlerExecutionDenial::new)?;
    candidate
        .initialize_field(
            &grant,
            select_field::<
                _,
                _,
                _,
                <ApprovedBusinessPaymentGrantNotBefore as RecordSelection>::Value,
                _,
                _,
            >(
                ApprovalRecords,
                ApprovedBusinessPaymentGrant,
                ApprovedBusinessPaymentGrantFacts,
                "ApprovedBusinessPaymentGrantNotBefore",
            ),
            0,
        )
        .map_err(HandlerExecutionDenial::new)?;
    candidate
        .initialize_field(
            &grant,
            select_field::<
                _,
                _,
                _,
                <ApprovedBusinessPaymentGrantNotAfter as RecordSelection>::Value,
                _,
                _,
            >(
                ApprovalRecords,
                ApprovedBusinessPaymentGrant,
                ApprovedBusinessPaymentGrantFacts,
                "ApprovedBusinessPaymentGrantNotAfter",
            ),
            u64::MAX,
        )
        .map_err(HandlerExecutionDenial::new)?;
    candidate
        .initialize_field(
            &grant,
            select_field::<
                _,
                _,
                _,
                <ApprovedBusinessPaymentGrantDelegationLimit as RecordSelection>::Value,
                _,
                _,
            >(
                ApprovalRecords,
                ApprovedBusinessPaymentGrant,
                ApprovedBusinessPaymentGrantFacts,
                "ApprovedBusinessPaymentGrantDelegationLimit",
            ),
            0,
        )
        .map_err(HandlerExecutionDenial::new)?;
    candidate
        .link(
            ApprovedBusinessPaymentGrantResource::reference(),
            format!("approved-payment-grant-resource:{key_text}"),
            &grant,
            created,
        )
        .map_err(HandlerExecutionDenial::new)?;
    candidate
        .link(
            ApprovedBusinessPaymentGrantGrantor::reference(),
            format!("approved-payment-grant-grantor:{key_text}"),
            initiator,
            &grant,
        )
        .map_err(HandlerExecutionDenial::new)?;
    candidate
        .link(
            ApprovedBusinessPaymentGrantGrantee::reference(),
            format!("approved-payment-grant-grantee:{key_text}"),
            &grantee_entity,
            &grant,
        )
        .map_err(HandlerExecutionDenial::new)
}
