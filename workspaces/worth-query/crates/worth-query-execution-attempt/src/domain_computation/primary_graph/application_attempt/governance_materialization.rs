use super::effect_program::WorthQueryApplicationRealizedEffect;
use super::{
    WorthQueryApplicationEffectProgram, WorthQueryCompleteApplicationReadSet,
    WorthQueryProjectedApplicationMutation,
};
use crate::domain_computation::primary_graph::application_attempt::effect_program::model::EffectProgramCore;

impl<Schema, Operation, Input, Scope>
    WorthQueryCompleteApplicationReadSet<
        Schema,
        Operation,
        Input,
        Scope,
        WorthQueryProjectedApplicationMutation,
    >
{
    pub(super) fn materialize_governance_program(
        self,
        effects: Vec<WorthQueryApplicationRealizedEffect>,
    ) -> WorthQueryApplicationEffectProgram<Schema, Operation, Input, Scope> {
        WorthQueryApplicationEffectProgram {
            savepoint_transaction: None,
            synchronous_outputs: Vec::new(),
            authored_stages: Vec::new(),
            producer_round_limits: crate::domain_computation::primary_graph::application_contribution::producer::synchronous_outputs::default_producer_round_bounds(),
            read_set: self,
            inbound_completion: None,

            core: EffectProgramCore {
                effects,
                conditional_definition: None,
                effect_posture: crate::domain_computation::provider_session::WorthQueryApplicationEffectPosture::Application,
                persistent_names: Default::default(),
                output_correspondence: Default::default(),
                retain_output_demand_observation: false,
                retain_client_observation: false,
                producer_required_invariants: &[],
                output_currentness_facts: None,
                content_attachments: Default::default(),
            },
        }
    }
}

// Each named program keeps its own type and constructor visibility at its owner.
macro_rules! governance_program {
    ($(#[$docs:meta])* $name:ident) => {
        $(#[$docs])*
        pub struct $name<Schema, Operation, Input, Scope> {
            program: WorthQueryApplicationEffectProgram<Schema, Operation, Input, Scope>,
        }

        impl<Schema, Operation, Input, Scope> $name<Schema, Operation, Input, Scope> {
            #[inline]
            pub(crate) fn application_program(
                &self,
            ) -> &WorthQueryApplicationEffectProgram<Schema, Operation, Input, Scope> {
                &self.program
            }

            pub(crate) fn into_inner(
                self,
            ) -> WorthQueryApplicationEffectProgram<Schema, Operation, Input, Scope> {
                self.program
            }
        }
    };
}

pub(super) use governance_program;
