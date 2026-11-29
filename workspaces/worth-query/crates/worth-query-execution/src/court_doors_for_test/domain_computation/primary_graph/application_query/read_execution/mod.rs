//! Doors under `domain_computation::primary_graph::application_query::read_execution`.
pub mod continuation_page {
    pub use crate::domain_computation::primary_graph::application_query::read_execution::continuation_page::read_continuation_page;
}
pub mod denial {
    pub use crate::domain_computation::primary_graph::application_query::read_execution::denial::WorthQueryApplicationReadExecutionDenialKind;
}
#[path = "dispatch_witness/mod.rs"]
pub mod dispatch_witness;
#[path = "entry_observation/mod.rs"]
pub mod entry_observation;
#[path = "interruption/mod.rs"]
pub mod interruption;
pub mod live_target {
    pub use crate::domain_computation::primary_graph::application_query::read_execution::live_target::read_live_target;
}
pub mod read_plan {
    pub use crate::domain_computation::primary_graph::application_query::read_execution::read_plan::ReadPlan;
}
pub mod tree_materialization {
    pub mod source_footprint {
        pub mod material_storage {
            pub use crate::domain_computation::primary_graph::application_query::read_execution::tree_materialization::source_footprint::material_storage::MaterialFootprintStorage;
        }
        pub use crate::domain_computation::primary_graph::application_query::read_execution::tree_materialization::source_footprint::normalize_source_footprint;
    }
}
pub use crate::domain_computation::primary_graph::application_query::read_execution::read_bounded_root_rows;
pub use worth_relational::facade::query::observe_collection_reads_for_test;
