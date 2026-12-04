//! Two independently authorized public entry reads retained as one entry.

use worth_query_declaration::facade::application_schema::ApplicationSchema;

pub use super::{
    Denial, WorthQueryAdmittedApplicationQueryPlan, WorthQueryApplicationProjection,
    WorthQueryManagedDerivedValue, WorthQueryManagedDerivedView,
};
use crate::basis::WorthQueryProductBranchLease;
pub use crate::domain_computation::primary_graph::application_query::derived_view::WorthQueryManagedDerivedViewKey;
pub use crate::domain_computation::primary_graph::application_query::WorthQueryApplicationOneShotResult;

mod read;
mod reconcile;
mod reconstruct_dependent;
mod reconstruct_lazy;
mod reconstruct_parallel;
pub mod reconstruction {
    //! Canonical membership staging and calling-thread custody for pair reconstruction.
    pub mod membership;
    pub mod owner_stage;
}
use super::super::super::reconstruction_denial;
mod refresh_batch;

mod coordination;
