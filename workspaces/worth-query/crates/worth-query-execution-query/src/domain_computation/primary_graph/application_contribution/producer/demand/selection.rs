use super::*;
use crate::domain_computation::primary_graph::output_reuse::compare_retained_output_dependencies;
use crate::domain_computation::primary_graph::output_reuse::compare_retained_output_witness;
use crate::domain_computation::primary_graph::output_reuse::require_installed_output_dependencies;
use crate::domain_computation::primary_graph::output_reuse::retained_output_settlement_is_verified;
use crate::domain_computation::primary_graph::output_reuse::OutputDependencySelection;
use crate::domain_computation::primary_graph::WorthQueryApplicationBasisSelectionIdentity;

type SelectedWithEntry<'a, Schema> = (
    WorthQuerySelectedApplicationProducer,
    &'a std::sync::Arc<super::super::registry::InstalledProducerProvider<Schema>>,
);

// Lifecycle inspection selects the producer for live output. Demand admission
// may instead rejoin an already committed Ready, which performs no producer run.
enum SelectionPurpose {
    Lifecycle,
    OutputDelivery,
}

mod native_restoration;
pub mod native_selection;
pub use native_selection::VerifiedAppliedParent;
mod recovered_candidates;
pub mod retained_liveness;
pub mod selected_basis;

pub use selected_basis::source_basis_is_admitted;

mod coordination;
