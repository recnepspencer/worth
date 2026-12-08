//! Public contract for the internal publication authority.

pub mod domain_computation {
    pub use crate::domain_computation::*;
}

pub mod application_aftermath {
    pub use crate::application_aftermath::*;
}

/// The application request surface: request, mutation, query, live-read,
/// output-demand, workflow, program-adoption, and capability delegation,
/// revocation, and elevation entry types, with the outcome and denial types
/// each request returns. Applications reach it as
/// `worth_query_host::facade::application_entry`.
pub mod application_entry {
    pub use crate::application_entry::*;

    pub use worth_query_execution::facade::primary_graph::{
        ObservationPolicy, WorthQueryConditionalSignalSubscriptionDenial,
    };
}

/// Internal Host entry points for settled-fork custody and feature refresh.
pub mod host_integration {
    pub use crate::application_entry::operation::durable_original::{
        open_expired_fork_settlement, WorthQueryExpiredForkOriginal,
        WorthQueryExpiredForkOriginalAdvance, WorthQueryExpiredForkOriginalClose,
        WorthQueryExpiredForkOriginalSettlement,
    };
    pub use crate::domain_refusal_code::stock_domain_refusal_code;
    pub use worth_query_execution::publication_boundary::authored_edit::{
        AuthoredStageDiscoveryContext, AuthoredStageImage,
    };
    pub use worth_query_execution::publication_boundary::WarmSessionAdmissionCache;
}
