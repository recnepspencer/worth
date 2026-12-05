pub use worth_query_execution_lineage::facade::primary_graph::invariant_projection::*;

/// Tier 3 compatibility for Execution integration and downstream consumers.
#[doc(hidden)]
#[deprecated(
    note = "Tier 3 will remove this name. Use WorthQueryApplicationProjectionAuthority."
)]
pub use WorthQueryApplicationProjectionAuthority as WorthQueryApplicationInvariantProjectionAuthority;

pub mod operation_reader {
    use std::marker::PhantomData;

    use worth_query_declaration::facade::application_schema::ApplicationEntityMarkerIdentity;
    use worth_query_installation::facade::{
        ApplicationReadableScalarValueBinding, ApplicationRelationRef, ApplicationSchema,
        OperationReads,
    };
    use crate::domain_computation::primary_graph::{WorthQueryInvariantEntityIdentity, WorthQueryInvariantProjectionDenial, WorthQueryInvariantRelation};
    use worth_query_execution_contracts::facade::WorthQueryInvariantProjectionTraversalDenial;
    pub use worth_query_execution_lineage::facade::primary_graph::invariant_projection::operation_reader::*;
    pub mod managed_index;
    pub mod original;
    pub mod output_availability;
    pub mod predecessor;
    mod settled_upstream;
    mod source_query_port;
    pub use predecessor::{
        BeforeDecisionReader, BeforeEntity, BeforeNameResolution, BeforeRelation,
    };
}
pub use operation_reader::predecessor::{
    BeforeDecisionReader, BeforeEntity, BeforeNameResolution, BeforeRelation,
};
