//! Pure workflow contract value types.
pub mod counters;
pub mod operation_output {
    //! Pure workflow operation origin record.
    pub mod origin;
    pub use origin::WorkflowOperationOrigin;
}
pub use counters::{
    WorthQueryWorkflowCompilationReuseCounters, WorthQueryWorkflowInstanceProgressCounters,
};
pub use operation_output::WorkflowOperationOrigin;
