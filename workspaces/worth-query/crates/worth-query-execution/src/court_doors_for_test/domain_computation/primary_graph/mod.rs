//! Doors under `domain_computation::primary_graph`.
#[path = "admitted_capture/mod.rs"]
pub mod admitted_capture;
#[path = "aggregate_observation/mod.rs"]
pub mod aggregate_observation;
#[path = "application_attempt/mod.rs"]
pub mod application_attempt;
#[path = "application_branch/mod.rs"]
pub mod application_branch;
#[path = "application_checkpoint/mod.rs"]
pub mod application_checkpoint;
#[path = "application_contribution/mod.rs"]
pub mod application_contribution;
#[path = "application_installation/mod.rs"]
pub mod application_installation;
#[path = "application_invariant/mod.rs"]
pub mod application_invariant;
#[path = "application_output_demand/mod.rs"]
pub mod application_output_demand;
#[path = "application_query/mod.rs"]
pub mod application_query;
#[path = "application_runtime/mod.rs"]
pub mod application_runtime;
#[path = "bootstrap_publication/mod.rs"]
pub mod bootstrap_publication;
#[path = "causal_inspection/mod.rs"]
pub mod causal_inspection;
#[path = "component_selection/mod.rs"]
pub mod component_selection;
#[path = "conditional_operation/mod.rs"]
pub mod conditional_operation;
#[path = "entity_resolution/mod.rs"]
pub mod entity_resolution;
#[path = "exact_basis_access/mod.rs"]
pub mod exact_basis_access;
#[path = "fact_verification_observation/mod.rs"]
pub mod fact_verification_observation;
#[path = "handler/mod.rs"]
pub mod handler;
#[path = "index_currency/mod.rs"]
pub mod index_currency;
#[path = "index_refresh/mod.rs"]
pub mod index_refresh;
#[path = "invariant_projection/mod.rs"]
pub mod invariant_projection;
#[path = "live_delivery/mod.rs"]
pub mod live_delivery;
pub mod output_binding_identity {
    pub use crate::domain_computation::primary_graph::output_binding_identity::OutputBindingIdentity;
}
pub mod output_family_identity {
    pub use crate::domain_computation::primary_graph::output_family_identity::OutputFamilyIdentity;
}
pub mod output_lineage {
    pub mod computation_source {
        pub use crate::domain_computation::primary_graph::output_lineage::computation_source::ComputationSourceEvidence;
    }
    pub mod current_output {
        pub use crate::domain_computation::primary_graph::output_lineage::current_output::RetainedOutputCurrentnessRead;
    }
    pub mod family_selection {
        pub mod checkpoint_priors {
            pub mod denial {
                pub use crate::domain_computation::primary_graph::output_lineage::family_selection::checkpoint_priors::denial::CheckpointPriorSelectionDenial;
                pub use crate::domain_computation::primary_graph::output_lineage::family_selection::checkpoint_priors::denial::CheckpointPriorStructure;
            }
            pub use crate::domain_computation::primary_graph::output_lineage::family_selection::checkpoint_priors::NativePriorCheckpointOutput;
        }
    }
    pub mod input_cutoff {
        pub mod selected_basis {
            pub use crate::domain_computation::primary_graph::output_lineage::input_cutoff::selected_basis::PreparedInputCutoffBasis;
        }
        pub mod stable_publication {
            pub mod source_registration {
                pub use crate::domain_computation::primary_graph::output_lineage::input_cutoff::stable_publication::source_registration::StableEqualityConsequence;
            }
            pub use crate::domain_computation::primary_graph::output_lineage::input_cutoff::stable_publication::fact_spans::StableFactSpans;
        }
        pub mod verification {
            pub mod pending_upstream {
                pub use crate::domain_computation::primary_graph::output_lineage::input_cutoff::verification::pending_upstream::upstream_settled;
            }
            pub mod refusal {
                pub use crate::domain_computation::primary_graph::output_lineage::input_cutoff::verification::refusal::InputCutoffVerificationStop;
            }
            pub mod source_facts {
                pub use crate::domain_computation::primary_graph::output_lineage::input_cutoff::verification::source_facts::marked_facts_permit_reuse;
            }
            pub use crate::domain_computation::primary_graph::output_lineage::input_cutoff::verification::InputCutoffDecision;
        }
        pub use crate::domain_computation::primary_graph::output_lineage::input_cutoff::RetainedInputCutoffCandidate;
    }
    pub mod input_reuse_key {
        pub use crate::domain_computation::primary_graph::output_lineage::input_reuse_key::PreparedInputReuseKey;
    }
    pub mod invalidation {
        pub mod computation_changes {
            pub use crate::domain_computation::primary_graph::output_lineage::invalidation::computation_changes::ComputationRegistration;
        }
        pub mod delivery {
            pub mod affected {
                pub mod posting_order {
                    pub use crate::domain_computation::primary_graph::output_lineage::invalidation::delivery::affected::posting_order::LogicalPostings;
                }
                pub use crate::domain_computation::primary_graph::output_lineage::invalidation::delivery::affected::mark_keys;
            }
        }
        pub mod derived {
            pub use crate::domain_computation::primary_graph::output_lineage::invalidation::derived::ConsumedOutputCurrentness;
            pub use crate::domain_computation::primary_graph::output_lineage::invalidation::derived::SettlementRegistrationStop;
            pub use crate::domain_computation::primary_graph::output_lineage::invalidation::derived::SourceSettlementCurrentness;
        }
        pub mod fact_key {
            pub use crate::domain_computation::primary_graph::output_lineage::invalidation::fact_key::FactPostingKey;

            pub use crate::domain_computation::primary_graph::application_contribution::producer::OutputSourceAddress;
        }
        pub mod full_verification {
            pub use crate::domain_computation::primary_graph::output_lineage::invalidation::full_verification::FullVerificationDecision;
            pub use crate::domain_computation::primary_graph::output_lineage::invalidation::full_verification::FullVerificationStop;
        }
        pub mod mark_state {
            pub use crate::domain_computation::primary_graph::output_lineage::invalidation::mark_state::FactPosting;
            pub use crate::domain_computation::primary_graph::output_lineage::invalidation::mark_state::FullVerificationReason;
            pub use crate::domain_computation::primary_graph::output_lineage::invalidation::mark_state::MarkState;
            pub use crate::domain_computation::primary_graph::output_lineage::invalidation::mark_state::SettlementCurrentness;
        }
        pub mod owner {
            pub use crate::domain_computation::primary_graph::output_lineage::invalidation::owner::SourceInvalidationOwner;
        }
        pub mod publication {
            pub use crate::domain_computation::primary_graph::output_lineage::invalidation::publication::register_republished;
        }
        pub mod query_coverage {
            pub mod marking {
                pub use crate::domain_computation::primary_graph::output_lineage::invalidation::query_coverage::marking::mark_query_reads;
            }
            pub use crate::domain_computation::primary_graph::output_lineage::invalidation::query_coverage::QueryReadBinding;
        }
        pub mod reestablishment {
            pub use crate::domain_computation::primary_graph::output_lineage::invalidation::reestablishment::ReadmittedNode;
        }
        pub mod settlement {
            pub mod posting_bindings {
                pub use crate::domain_computation::primary_graph::output_lineage::invalidation::settlement::posting_bindings::PostingBindings;
                pub use crate::domain_computation::primary_graph::output_lineage::invalidation::settlement::posting_bindings::bind;
            }
            pub mod posting_projection {
                pub use crate::domain_computation::primary_graph::output_lineage::invalidation::settlement::posting_projection::PostingProjection;
            }
            pub mod posting_removal {
                pub use crate::domain_computation::primary_graph::output_lineage::invalidation::settlement::posting_removal::remove;
            }
            pub mod postings {
                pub use crate::domain_computation::primary_graph::output_lineage::invalidation::settlement::postings::PreparedPostingOrdinals;
                pub use crate::domain_computation::primary_graph::output_lineage::invalidation::settlement::postings::ProjectedKey;
                pub use crate::domain_computation::primary_graph::output_lineage::invalidation::settlement::postings::group_projected;
            }
            pub use crate::domain_computation::primary_graph::output_lineage::invalidation::settlement::SettlementRegistration;
        }
        pub mod source_alignment {
            pub use crate::domain_computation::primary_graph::output_lineage::invalidation::source_alignment::SnapshotAlignedMarkState;
        }
        pub mod verification {
            pub use crate::domain_computation::primary_graph::output_lineage::invalidation::verification::DirtyReverification;
            pub use crate::domain_computation::primary_graph::output_lineage::invalidation::verification::SettlementVerificationStop;
        }
    }
    pub mod native_output_witness {
        pub mod retirement {
            pub use crate::domain_computation::primary_graph::output_lineage::native_output_witness::retirement::native_metadata;
        }
        pub use crate::domain_computation::primary_graph::output_lineage::native_output_witness::PreparedNativeOutputWitness;
        pub use crate::domain_computation::primary_graph::output_lineage::native_output_witness::SealedNativeOutputWitness;
    }
    pub mod native_prior_checkpoint {
        pub use crate::domain_computation::primary_graph::output_lineage::native_prior_checkpoint::NativePriorCheckpointLocator;
    }
    pub mod prepared_slot {
        pub mod computation {
            pub use crate::domain_computation::primary_graph::output_lineage::prepared_slot::computation::PreparedComputationCustody;
        }
        pub use crate::domain_computation::primary_graph::output_lineage::prepared_slot::CancelledLineageSlot;
        pub use crate::domain_computation::primary_graph::output_lineage::prepared_slot::PreparedOutputLineageSlot;
    }
    pub mod recorded_output {
        pub use crate::domain_computation::primary_graph::output_lineage::recorded_output::RecordedOutput;
        pub use crate::domain_computation::primary_graph::output_lineage::recorded_output::RecordedOutputMutable;
    }
    pub mod recorded_source_identity {
        pub use crate::domain_computation::primary_graph::output_lineage::recorded_source_identity::RecordedSourceIdentity;
    }
    pub mod required_publication {
        pub mod head {
            pub use crate::domain_computation::primary_graph::output_lineage::required_publication::head::SelectedRequiredPublicationHead;
        }
    }
    pub mod required_settlement {
        pub mod current_accepted {
            pub use crate::domain_computation::primary_graph::output_lineage::required_settlement::current_accepted::CurrentAcceptedResult;

            pub use crate::domain_computation::primary_graph::output_lineage::required_settlement::current_accepted::CurrentAcceptedOutput;

            pub use crate::domain_computation::primary_graph::invariant_projection::consumed_output::SelectedPendingConsumedOutput;
        }
        pub use crate::domain_computation::primary_graph::output_lineage::required_settlement::AcceptedCurrentCandidate;
        pub use crate::domain_computation::primary_graph::output_lineage::required_settlement::RequiredSettlementStop;
    }
    pub mod resolution {
        pub use crate::domain_computation::primary_graph::output_lineage::resolution::latest_output_matching;
    }
    pub mod restoration {
        pub use crate::domain_computation::primary_graph::output_lineage::restoration::PriorOutputOrigin;
    }
    pub mod retained_computation {
        pub use crate::domain_computation::primary_graph::output_lineage::retained_computation::PriorComputationRecord;
        pub use crate::domain_computation::primary_graph::output_lineage::retained_computation::RecordedComputation;
    }
    pub mod semantic_source {
        pub use crate::domain_computation::primary_graph::output_lineage::semantic_source::SemanticSource;
    }
    pub mod settlement_identity {
        pub use crate::domain_computation::primary_graph::output_lineage::settlement_identity::RecordedSettlementIdentity;
    }
    pub mod source_facts {
        pub use crate::domain_computation::primary_graph::output_lineage::source_facts::RetainedSourceFacts;
    }
    pub use crate::domain_computation::primary_graph::output_lineage::ProductCoordinate;
    pub use crate::domain_computation::primary_graph::output_lineage::WorthQueryApplicationOutputLineage;
    pub use crate::domain_computation::primary_graph::output_lineage::WorthQueryCurrentOutputFamilyResolution;
    pub use crate::domain_computation::primary_graph::output_lineage::WorthQueryPriorOutputBindingResolution;
}
pub mod output_reuse {
    pub mod selection {
        pub use crate::domain_computation::primary_graph::output_reuse::selection::compare_retained_output_dependencies;
        pub use crate::domain_computation::primary_graph::output_reuse::selection::compare_retained_output_witness;
        pub use crate::domain_computation::primary_graph::output_reuse::selection::OutputDependencySelection;
    }
}
pub mod product_operation {
    pub mod correction_source {
        pub mod material {
            pub mod source_outputs {
                pub mod preflight {
                    pub use crate::domain_computation::primary_graph::product_operation::correction_source::material::source_outputs::preflight::validate_witness;
                }
                pub use crate::domain_computation::primary_graph::product_operation::correction_source::material::source_outputs::read_checked;
            }
            pub use crate::domain_computation::primary_graph::product_operation::correction_source::material::finish_derivation;
        }
        pub mod restored_support {
            pub mod eligibility {
                pub use crate::domain_computation::primary_graph::product_operation::correction_source::restored_support::eligibility::compare;
            }
            pub mod overlap {
                pub use crate::domain_computation::primary_graph::product_operation::correction_source::restored_support::overlap::select;
            }
        }
    }
    pub mod generated_materialization {
        pub mod restoration {
            pub mod failure {
                pub use crate::domain_computation::primary_graph::product_operation::generated_materialization::restoration::failure::preparation_failure_cause;
            }
        }
        pub use crate::domain_computation::primary_graph::product_operation::generated_materialization::ProducerQualification;
    }
    pub mod program_adoption {
        pub mod custody {
            pub mod recovery {
                pub mod readmission {
                    pub use crate::domain_computation::primary_graph::product_operation::program_adoption::custody::recovery::readmission::recovery_execution;
                }
            }
        }
    }
    pub mod query {
        pub use crate::domain_computation::primary_graph::product_operation::query::selection_denial;
    }
    pub mod shared_query_basis {
        pub use crate::domain_computation::primary_graph::product_operation::shared_query_basis::SelectedQueryBasisRetentionStop;
    }
}
pub mod program_occurrence {
    pub mod activation_cell {
        pub use crate::domain_computation::primary_graph::program_occurrence::activation_cell::WorthQueryProgramActivationCell;
    }
    pub mod revision_rendering {
        pub use crate::domain_computation::primary_graph::program_occurrence::revision_rendering::program_revision_rendering;
    }
    pub use crate::domain_computation::primary_graph::program_occurrence::WorthQueryInstalledProgramSupport;
}
#[path = "provider/mod.rs"]
pub mod provider;
pub mod publication_request_denial {
    pub use crate::domain_computation::primary_graph::publication_request_denial::publication;
}
pub mod resolution_denial {
    pub use crate::domain_computation::primary_graph::resolution_denial::query_read_resolution_denial;
}
pub mod root {
    pub mod index_installation {
        pub use crate::domain_computation::primary_graph::root::index_installation::{
            install_primary_graph_indexes, register_primary_graph_indexes, IndexInstallationPosture,
        };
    }
}
#[path = "schema_layout/mod.rs"]
pub mod schema_layout;
pub mod source_disclosure {
    pub mod inspection {
        pub use crate::domain_computation::primary_graph::source_disclosure::inspection::OriginalSourceInspectionDisclosure;
    }
    pub mod inspection_capture {
        pub use crate::domain_computation::primary_graph::source_disclosure::inspection_capture::capture_inspection;
    }
}
pub mod source_facts {
    pub mod allocation {
        pub use crate::domain_computation::primary_graph::source_facts::allocation::SourceFactsAllocation;
    }
    pub mod revisions {
        pub use crate::domain_computation::primary_graph::source_facts::revisions::WorthQueryObservedAdjacencyRevision;
        pub use crate::domain_computation::primary_graph::source_facts::revisions::WorthQueryObservedFieldRevision;
    }
    pub use crate::domain_computation::primary_graph::source_facts::SourceFacts;
}
pub mod structural_walk {
    pub mod read {
        pub use crate::domain_computation::primary_graph::structural_walk::read::StructuralWalkQuery;
    }
    pub use crate::domain_computation::primary_graph::structural_walk::StructuralWalkObservation;
}
pub mod value_decode {
    pub mod session {
        pub use crate::domain_computation::primary_graph::value_decode::session::ValueDecodeSession;
    }
    pub mod state {
        pub use crate::domain_computation::primary_graph::value_decode::state::ValueDecodeState;
    }
}
#[path = "workflow/mod.rs"]
pub mod workflow;
pub use crate::domain_computation::primary_graph::application_attempt::compare_and_commit::commit_outcome::denial::WorthQueryApplicationCommitDenialKind;
pub use crate::domain_computation::primary_graph::application_attempt::compare_and_commit::commit_outcome::WorthQueryApplicationCommitOutcome;
pub use crate::domain_computation::primary_graph::entity_key::WorthQueryApplicationEntityKey;

pub use worth_query_execution_lineage::facade::primary_graph::derived_source;
pub use worth_query_execution_lineage::facade::primary_graph::source_read_verification;
