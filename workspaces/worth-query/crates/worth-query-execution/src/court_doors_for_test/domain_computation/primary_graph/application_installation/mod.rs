//! Doors under `domain_computation::primary_graph::application_installation`.
pub mod program {
    pub mod demand {
        pub mod unavailable {
            pub use crate::domain_computation::primary_graph::application_installation::program::demand::unavailable::admit_unavailable_completion;
        }
    }
    pub mod supported_program {
        pub use crate::domain_computation::primary_graph::application_installation::program::supported_program::WorthQuerySupportedProgramRecord;
    }
}
