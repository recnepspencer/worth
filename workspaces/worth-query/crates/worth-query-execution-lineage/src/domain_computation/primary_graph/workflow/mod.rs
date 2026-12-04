//! Pure workflow contract value types.
pub mod operation_output {
    //! Pure workflow operation origin record.
    pub mod origin;
    pub use origin::WorkflowOperationOrigin;
}
pub use operation_output::WorkflowOperationOrigin;
