//! Doors under `domain_computation::primary_graph::invariant_projection`.
pub mod consumed_output {
    pub mod verification {
        pub use crate::domain_computation::primary_graph::invariant_projection::consumed_output::verification::ConsumedOutputVerification;
        pub use crate::domain_computation::primary_graph::invariant_projection::consumed_output::verification::ConsumedOutputVerificationStop;
        pub use crate::domain_computation::primary_graph::invariant_projection::consumed_output::verification::EvidenceView;
    }
    pub use crate::domain_computation::primary_graph::invariant_projection::consumed_output::ConsumedOutputEvidence;
}
pub mod operation_reader {
    pub mod computation_calls {
        pub mod sequence {
            pub mod tree {
                pub use crate::domain_computation::primary_graph::invariant_projection::operation_reader::computation_calls::sequence::tree::build;
                pub use crate::domain_computation::primary_graph::invariant_projection::operation_reader::computation_calls::sequence::tree::summary;
                pub use crate::domain_computation::primary_graph::invariant_projection::operation_reader::computation_calls::sequence::tree::visit;
            }
            pub use crate::domain_computation::primary_graph::invariant_projection::operation_reader::computation_calls::sequence::Call;
            pub use crate::domain_computation::primary_graph::invariant_projection::operation_reader::computation_calls::sequence::CallSequenceDenial;
            pub use crate::domain_computation::primary_graph::invariant_projection::operation_reader::computation_calls::sequence::CallVisit;
            pub use crate::domain_computation::primary_graph::invariant_projection::operation_reader::computation_calls::sequence::ComputationCallSequence;
            pub use crate::domain_computation::primary_graph::invariant_projection::operation_reader::computation_calls::sequence::Node;
        }
        pub use crate::domain_computation::primary_graph::invariant_projection::operation_reader::computation_calls::ComputationCallAccounting;
        pub use crate::domain_computation::primary_graph::invariant_projection::operation_reader::computation_calls::ComputationCallCharge;
    }
    pub mod current_output {
        pub mod resolution {
            pub mod cardinality {
                pub use crate::domain_computation::primary_graph::invariant_projection::operation_reader::current_output::resolution::cardinality::CurrentOutputCardinality;
                pub use crate::domain_computation::primary_graph::invariant_projection::operation_reader::current_output::resolution::cardinality::classify_current_entities;
            }
        }
    }
    pub mod decision_plan {
        pub mod field_presence {
            pub use crate::domain_computation::primary_graph::invariant_projection::operation_reader::decision_plan::field_presence::may_write;
        }
    }
    pub mod decision_reads {
        pub use crate::domain_computation::primary_graph::invariant_projection::operation_reader::decision_reads::DecisionReadOutcome;
        pub use crate::domain_computation::primary_graph::invariant_projection::operation_reader::decision_reads::DecisionReads;
        pub use crate::domain_computation::primary_graph::invariant_projection::operation_reader::decision_reads::FailedDecisionRead;
    }
}
pub mod work {
    pub use crate::domain_computation::primary_graph::invariant_projection::work::WorthQueryInvariantProjectionWorkBudget;
}
