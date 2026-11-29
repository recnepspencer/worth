//! HTTP projection of an already-raised query admission stop.
use super::*;
use worth_query_host::facade::{
    application_contribution::{
        WorthQueryManagedComputationResourceDenial as Resource, WorthQueryMemoryLimitLevel,
    },
    primary_graph::WorthQueryProviderSessionDenialKind as Session,
};
#[test]
fn query_admission_request_stops_keep_the_existing_request_instruction() {
    // The opening contract treats insufficient caller work or declared bytes
    // as a correctable request; current process pressure alone is retried.
    for denial in [
        Resource::WorkExhausted,
        Resource::MemoryLimit {
            level: WorthQueryMemoryLimitLevel::Declared,
            requested: 7,
            admitted: 3,
        },
    ] {
        let cause = Session::ExecutionResource {
            denial,
            partition_identity: None,
            policy_ancestor: None,
        };
        assert_eq!(
            admission(WorthQueryApplicationQueryAdmissionDenialKind::ExecutionRequest(cause)),
            BankHttpDenial::new(Kind::MalformedRequest, Next::CorrectRequest)
        );
    }
}

#[test]
fn product_selection_preserves_wire_status_and_next_action() {
    use worth_query_host::facade::{
        primary_graph::WorthQueryProductBranchAdmissionDenial as Selection,
        product::WorthQueryProductBranchAdmissionRefusalKind as Refusal,
    };

    let cases: &[(&[Refusal], Kind, Next, u16)] = &[
        (
            &[
                Refusal::RetiredBranch,
                Refusal::StaleIncarnation,
                Refusal::IncarnationChanged,
                Refusal::ObservationStaleSourceHead,
            ],
            Kind::Stale,
            Next::Refresh,
            409,
        ),
        (
            &[
                Refusal::OwnerUnavailable,
                Refusal::ProductActivationUnavailable,
                Refusal::RelationalBasisUnavailable,
                Refusal::RelationalSnapshotUnavailable,
                Refusal::BridgeSourceUnavailable,
            ],
            Kind::Unavailable,
            Next::Retry,
            503,
        ),
        (
            &[
                Refusal::ObservationIdentityExhausted,
                Refusal::RetentionIdentityExhausted,
                Refusal::SnapshotIdentityExhausted,
            ],
            Kind::ResourceExhausted,
            Next::ContactOperator,
            429,
        ),
        (
            &[
                Refusal::ObservationCapacityExhausted,
                Refusal::CustodyCapacityExhausted,
                Refusal::ActiveSnapshotCapacityExhausted {
                    maximum_active_snapshots: 1,
                },
                Refusal::RetentionCapacityExhausted,
            ],
            Kind::ResourceExhausted,
            Next::Retry,
            429,
        ),
    ];
    for &(refusals, kind, action, status) in cases {
        for &refusal in refusals {
            let response = product_selection(Selection::Refused(refusal));
            assert_eq!(response, BankHttpDenial::new(kind, action), "{refusal:?}");
            assert_eq!(
                super::super::operator_denial::response_status(response.kind).as_u16(),
                status
            );
        }
    }
}
