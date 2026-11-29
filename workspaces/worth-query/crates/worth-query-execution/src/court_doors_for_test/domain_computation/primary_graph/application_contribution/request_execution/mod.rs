//! Doors under `domain_computation::primary_graph::application_contribution::request_execution`.
#[path = "advancement/mod.rs"]
pub mod advancement;
pub mod test_placement {
    pub use crate::domain_computation::primary_graph::application_contribution::request_execution::test_placement::FixturePlacement;
    pub use crate::domain_computation::primary_graph::application_contribution::request_execution::test_placement::PLACEMENT;
    pub use crate::domain_computation::primary_graph::application_contribution::request_execution::test_placement::REQUEST_BUDGET;
    pub use crate::domain_computation::primary_graph::application_contribution::request_execution::test_placement::certification_failure;
    pub use crate::domain_computation::primary_graph::application_contribution::request_execution::test_placement::certify;
    pub use crate::domain_computation::primary_graph::application_contribution::request_execution::test_placement::test_policy;
}
pub use crate::domain_computation::primary_graph::application_contribution::request_execution::QueryMemoryReservation;
pub use crate::domain_computation::primary_graph::application_contribution::request_execution::QueryRequestExecution;
pub use crate::domain_computation::primary_graph::application_contribution::request_execution::Resource;
