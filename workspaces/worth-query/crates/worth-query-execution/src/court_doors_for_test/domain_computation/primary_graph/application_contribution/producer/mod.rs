//! Doors under `domain_computation::primary_graph::application_contribution::producer`.
pub mod demand {
    pub mod bridge_denial {
        pub use crate::domain_computation::primary_graph::application_contribution::producer::demand::bridge_denial::bridge_denial_kind;
    }
    pub mod checkpoint_delivery {
        pub use crate::domain_computation::primary_graph::application_contribution::producer::demand::checkpoint_delivery::PreparedSelectedDelivery;
    }
    pub mod progression {
        pub mod required_wave {
            pub mod drive {
                pub mod member_refusal {
                    pub use crate::domain_computation::primary_graph::application_contribution::producer::demand::progression::required_wave::drive::member_refusal::RefusalCustody;
                    pub use crate::domain_computation::primary_graph::application_contribution::producer::demand::progression::required_wave::drive::member_refusal::RefusalEnd;
                    pub use crate::domain_computation::primary_graph::application_contribution::producer::demand::progression::required_wave::drive::member_refusal::RefusalRow;
                    pub use crate::domain_computation::primary_graph::application_contribution::producer::demand::progression::required_wave::drive::member_refusal::RefusingMember;
                }
                pub mod member_stop {
                    pub use crate::domain_computation::primary_graph::application_contribution::producer::demand::progression::required_wave::drive::member_stop::StopRecording;
                }
            }
            pub mod frontier {
                pub mod selection {
                    pub use crate::domain_computation::primary_graph::application_contribution::producer::demand::progression::required_wave::frontier::selection::MemberInput;
                }
                pub use crate::domain_computation::primary_graph::application_contribution::producer::demand::progression::required_wave::frontier::DependencySchedule;
                pub use crate::domain_computation::primary_graph::application_contribution::producer::demand::progression::required_wave::frontier::MemberState;
                pub use crate::domain_computation::primary_graph::application_contribution::producer::demand::progression::required_wave::frontier::RequiredFrontier;
                pub use crate::domain_computation::primary_graph::application_contribution::producer::demand::progression::required_wave::frontier::RequiredMember;
            }
            pub mod performed {
                pub mod certification {
                    pub mod current_basis {
                        pub use crate::domain_computation::primary_graph::application_contribution::producer::demand::progression::required_wave::performed::certification::current_basis::CurrentBasis;
                    }
                    pub use crate::domain_computation::primary_graph::application_contribution::producer::demand::progression::required_wave::performed::certification::CurrentProof;
                }
                pub mod ordinary {
                    pub use crate::domain_computation::primary_graph::application_contribution::producer::demand::progression::required_wave::performed::ordinary::DecisionInput;
                }
                pub use crate::domain_computation::primary_graph::application_contribution::producer::demand::progression::required_wave::performed::PerformedMembers;
                pub use crate::domain_computation::primary_graph::application_contribution::producer::demand::progression::required_wave::performed::SelectedDecisionInput;
            }
            pub mod queued {
                pub use crate::domain_computation::primary_graph::application_contribution::producer::demand::progression::required_wave::queued::QueuedRequiredRoots;
            }
            pub mod selection {
                pub use crate::domain_computation::primary_graph::application_contribution::producer::demand::progression::required_wave::selection::select_required_basis;
            }
            pub use crate::domain_computation::primary_graph::application_contribution::producer::demand::progression::required_wave::denial;
        }
        pub use crate::domain_computation::primary_graph::application_contribution::producer::demand::progression::denial;
    }
    pub mod required_continuations {
        pub use crate::domain_computation::primary_graph::application_contribution::producer::demand::required_continuations::RequiredContinuations;
        pub use crate::domain_computation::primary_graph::application_contribution::producer::demand::required_continuations::TypedRequiredSuccessor;
    }
    pub mod scheduling_progression {
        pub use crate::domain_computation::primary_graph::application_contribution::producer::demand::scheduling_progression::scheduling_refusal;
    }
    pub mod selection {
        pub mod retained_liveness {
            pub use crate::domain_computation::primary_graph::application_contribution::producer::demand::selection::retained_liveness::denial;
            pub use crate::domain_computation::primary_graph::application_contribution::producer::demand::selection::retained_liveness::read;
        }
        pub mod selected_basis {
            pub use crate::domain_computation::primary_graph::application_contribution::producer::demand::selection::selected_basis::source_basis_is_admitted;
        }
    }
}
pub mod execution {
    pub mod denial {
        pub mod content_identity {
            pub use crate::domain_computation::primary_graph::application_contribution::producer::execution::denial::content_identity::identity_failed;
        }
        pub mod request_execution {
            pub use crate::domain_computation::primary_graph::application_contribution::producer::execution::denial::request_execution::kind;
        }
        pub mod source_readmission {
            pub use crate::domain_computation::primary_graph::application_contribution::producer::execution::denial::source_readmission::admission_authority_rejection;
            pub use crate::domain_computation::primary_graph::application_contribution::producer::execution::denial::source_readmission::execution_authority_rejection;
            pub use crate::domain_computation::primary_graph::application_contribution::producer::execution::denial::source_readmission::managed_authority_rejection;
            pub use crate::domain_computation::primary_graph::application_contribution::producer::execution::denial::source_readmission::query_admission_denied;
            pub use crate::domain_computation::primary_graph::application_contribution::producer::execution::denial::source_readmission::selected_source_read_denied;
        }
        pub use crate::domain_computation::primary_graph::application_contribution::producer::execution::denial::ProducerExecutionStop;
        pub use crate::domain_computation::primary_graph::application_contribution::producer::execution::denial::denial;
        pub use crate::domain_computation::primary_graph::application_contribution::producer::execution::denial::execution_failed;
        pub use crate::domain_computation::primary_graph::application_contribution::producer::execution::denial::failed;
        pub use crate::domain_computation::primary_graph::application_contribution::producer::execution::denial::projection_budget;
    }
    pub mod outcome {
        pub use crate::domain_computation::primary_graph::application_contribution::producer::execution::outcome::commit_receipt;
    }
    pub mod prepared_plan {
        pub mod canonical_apply {
            pub use crate::domain_computation::primary_graph::application_contribution::producer::execution::prepared_plan::canonical_apply::CanonicalApplyCursor;
        }
        pub use crate::domain_computation::primary_graph::application_contribution::producer::execution::prepared_plan::OwnerPlan;
    }
}
pub mod output_equivalence_contract {
    pub use crate::domain_computation::primary_graph::application_contribution::producer::output_equivalence_contract::InstalledProducerOutputEquivalence;
    pub use crate::domain_computation::primary_graph::application_contribution::producer::output_equivalence_contract::seal;
}
pub mod output_evaluation {
    pub mod native {
        pub use crate::domain_computation::primary_graph::application_contribution::producer::output_evaluation::native::dependency_matches_output;
    }

    pub use crate::domain_computation::primary_graph::application_contribution::producer::output_evaluation::ProducerOutputEvaluation;
}
pub mod registry {
    pub mod checkpoint {
        pub use crate::domain_computation::primary_graph::application_contribution::producer::registry::checkpoint::installed_checkpoint_producer;
        pub use crate::domain_computation::primary_graph::application_contribution::producer::registry::checkpoint::validate_checkpoint_output_meaning;
    }
    pub mod operation_binding_uniqueness {
        pub use crate::domain_computation::primary_graph::application_contribution::producer::registry::operation_binding_uniqueness::duplicate_operation_binding;
    }
    pub mod output_family_inventory {
        pub use crate::domain_computation::primary_graph::application_contribution::producer::registry::output_family_inventory::declared_output_family_bindings;
    }
    pub mod scope_ownership {
        pub use crate::domain_computation::primary_graph::application_contribution::producer::registry::scope_ownership::require_family_agreement;
    }
    pub mod semantic_edition {
        pub use crate::domain_computation::primary_graph::application_contribution::producer::registry::semantic_edition::InstalledProducerEdition;
    }
    pub use crate::domain_computation::primary_graph::application_contribution::producer::registry::DeclaredProducerBinding;
    pub use crate::domain_computation::primary_graph::application_contribution::producer::registry::InstalledProducerProvider;
}
pub mod scheduling {
    pub use crate::domain_computation::primary_graph::application_contribution::producer::scheduling::WorthQueryInstalledOutputProducerRoute;
}
pub use crate::domain_computation::primary_graph::application_contribution::producer::WorthQueryProducerCommitAuthority;
/// The orphan backstop's walk (PR C C4 r5).
pub use crate::domain_computation::primary_graph::application_contribution::producer::synchronous_outputs::court_doors_for_test::first_orphan_for_test;
/// The successor round's #277 conversion predicate (PR C C4 r6).
pub use crate::domain_computation::primary_graph::application_contribution::producer::synchronous_outputs::court_doors_for_test::{admission_converts_to_prior_effect_for_test, converts_to_prior_effect_for_test};
