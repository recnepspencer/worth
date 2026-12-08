pub mod application_basis;
pub mod conditional_definition;
pub mod context;
pub mod correction_source {
    pub mod intent;
    pub mod key;
    pub use intent::WorthQueryCorrectionIntent;
    pub use key::WorthQueryCorrectionCommandKey;
}
pub mod current_read;
pub mod operation;
pub mod reading;
mod security_basis;
mod shared_query_basis;
pub mod warm_principal_admission;

pub mod query {
    use super::WorthQuerySelectedProductOperation;
    mod managed_index_readiness;
    pub mod retained;

    /// Preserve the original request stop instead of relabeling it as a basis mismatch.
    pub fn selection_denial(
        stop: crate::basis::WorthQueryProductBranchAdmissionDenial,
        query_name: &str,
    ) -> crate::domain_computation::primary_graph::WorthQueryApplicationQueryAdmissionDenial {
        use crate::basis::WorthQueryProductBranchAdmissionDenial as Branch;
        use crate::domain_computation::primary_graph::WorthQueryApplicationQueryAdmissionDenialKind as Kind;
        use crate::domain_computation::WorthQueryProviderSessionControlStopKind as Stop;
        let kind = match stop {
            Branch::Stopped(Err(Stop::Cancelled)) => Kind::Cancelled,
            Branch::Stopped(Err(Stop::TimedOut)) => Kind::DeadlineExceeded,
            _ => Kind::ForeignBasis,
        };
        crate::domain_computation::primary_graph::WorthQueryApplicationQueryAdmissionDenial::new(
            kind, query_name,
        )
    }
}

pub use conditional_definition::{
    WorthQueryAdmittedApplicationConditionalDefinition,
    WorthQueryCheckedApplicationConditionalDefinition,
};
pub use context::{WorthQueryProductEntry, WorthQuerySelectedProductOperation};
pub use correction_source::WorthQueryCorrectionIntent;
pub use reading::WorthQuerySessionReadingDenial;
pub use security_basis::{
    SelectedPermissionSecurityStop, WorthQueryProductSecurityBasis,
    WorthQuerySelectedPermissionSecurityBasis,
};
