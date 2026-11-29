//! Doors under `domain_computation::primary_graph::admitted_capture`.
pub mod retained_stage {
    pub use crate::domain_computation::primary_graph::admitted_capture::retained_stage::run_retained_stage;
}
pub use crate::domain_computation::primary_graph::admitted_capture::checkpoint;
pub use crate::domain_computation::primary_graph::admitted_capture::CaptureStop;
