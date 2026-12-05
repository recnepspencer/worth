use crate::basis::WorthQueryProductBranchAdmissionDenial;
use crate::basis::WorthQueryProductBranchAdmissionRefusalKind as AdmissionRefusal;

use worth_query_execution_attempt::facade::ports::PrimaryGraphProviderInternalPort as _;
use worth_query_execution_runtime::facade::ports::ProductRuntimeInternalPort as _;

fn map_registration_denial(
    denial: crate::domain_computation::primary_graph::application_query::resource_lifecycle::WorthQueryApplicationBasisRegistrationDenial,
) -> WorthQueryProductBranchAdmissionDenial {
    use crate::domain_computation::primary_graph::application_query::resource_lifecycle::WorthQueryApplicationBasisRegistrationDenial as Registration;
    use worth_relational::facade::branch::RelationalBranchBasisDenial as Basis;
    use worth_relational::facade::snapshots::RelationalSnapshotAdmissionDenial as Snapshot;
    match denial {
        Registration::Basis(Basis::RetentionCapacityExhausted) => {
            WorthQueryProductBranchAdmissionDenial::Refused(
                AdmissionRefusal::RetentionCapacityExhausted,
            )
        }
        Registration::Basis(Basis::RetentionIdentityExhausted) => {
            WorthQueryProductBranchAdmissionDenial::Refused(
                AdmissionRefusal::RetentionIdentityExhausted,
            )
        }
        Registration::Basis(Basis::SnapshotIdentityExhausted) => {
            WorthQueryProductBranchAdmissionDenial::Refused(
                AdmissionRefusal::SnapshotIdentityExhausted,
            )
        }
        Registration::Basis(_) => WorthQueryProductBranchAdmissionDenial::Refused(
            AdmissionRefusal::RelationalBasisUnavailable,
        ),
        Registration::Snapshot(Snapshot::ActiveSnapshotCapacityExhausted {
            maximum_active_snapshots,
        }) => WorthQueryProductBranchAdmissionDenial::Refused(
            AdmissionRefusal::ActiveSnapshotCapacityExhausted {
                maximum_active_snapshots,
            },
        ),
        Registration::Snapshot(Snapshot::SnapshotIdentityExhausted) => {
            WorthQueryProductBranchAdmissionDenial::Refused(
                AdmissionRefusal::SnapshotIdentityExhausted,
            )
        }
        Registration::Snapshot(Snapshot::ForeignRuntime { .. }) => {
            WorthQueryProductBranchAdmissionDenial::Refused(
                AdmissionRefusal::RelationalSnapshotUnavailable,
            )
        }
    }
}

mod coordination;
