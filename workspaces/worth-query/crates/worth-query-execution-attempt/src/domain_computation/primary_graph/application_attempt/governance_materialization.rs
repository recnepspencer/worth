//! Sealed custody for an exactly derived governance lifecycle program.

use super::effect_validation::denial;
use super::elevation_lifecycle_effects::lifecycle_effects_are_exact;
use super::elevation_lifecycle_emission::append_lifecycle_emission;
use super::provider_execution::elevation_currentness::WorthQueryElevationCommitCurrentness;
use super::WorthQueryApplicationCommitOutcome;
use crate::domain_computation::authorization::WorthQueryAdmittedApplicationOperation;
use worth_query_declaration::lifecycle_effect_derivation_authority::DerivedApplicationCapabilityLifecycleEffect;
use worth_query_execution_contracts::facade::WorthQueryApplicationAttemptDenialKind;
use worth_query_execution_runtime::facade::WorthQueryApplicationAttemptDenial;

pub(super) mod sealed {
    pub(in crate::domain_computation::primary_graph::application_attempt) trait Sealed {}
}

pub(super) type GovernanceReadSet<S, O, I, E> =
    WorthQueryCompleteApplicationReadSet<S, O, I, E, WorthQueryProjectedApplicationMutation>;

/// Runtime direct entry checks direct-operation denial for every kind. Only
/// predecessor-bearing transitions also accept a supplied denial at the
/// program entrance, where it returns the predecessor with the denial.
#[derive(Clone, Copy)]
pub enum DirectDenial {
    DirectOnly,
    CarriesPredecessor,
}

/// An installed lifecycle's immutable binding and the facts and effects derived
/// from it. Only the completed projected read set can mint its sealed program.
/// Commit readmission checks installation and live authority. It never
/// re-derives the carried facts or effects.
#[allow(
    private_bounds,
    reason = "Only the governance materialization owner may declare kinds"
)]
pub trait GovernanceLifecycleKind: sealed::Sealed {
    type Binding;
    type Outcome;
    type Predecessor;
    type Target<'a, S: 'a, E: 'a>;

    const REQUIRED: WorthQueryApplicationAttemptDenialKind;
    const MISMATCH: WorthQueryApplicationAttemptDenialKind;
    const DIRECT_DENIAL: DirectDenial;

    fn take_binding<S, O, I, E>(
        admission: &mut WorthQueryAdmittedApplicationOperation<S, O, I, E>,
    ) -> Option<Self::Binding>;

    fn has_replay_binding<S, O, I, E>(
        admission: &WorthQueryAdmittedApplicationOperation<S, O, I, E>,
    ) -> bool;
    fn replay_predecessor(binding: Self::Binding) -> Self::Predecessor;

    fn expected_effects<'binding, 'a, S: 'a, O, I, E, Entity: 'a>(
        binding: &'binding Self::Binding,
        reads: &GovernanceReadSet<S, O, I, E>,
        target: Self::Target<'a, S, Entity>,
    ) -> Result<GovernanceEffects<'binding>, WorthQueryApplicationAttemptDenial>;

    fn currentness(binding: &Self::Binding) -> WorthQueryElevationCommitCurrentness;
    fn outcome(
        outcome: WorthQueryApplicationCommitOutcome,
        binding: Self::Binding,
    ) -> Self::Outcome;
    fn advancement_result_lost(outcome: WorthQueryApplicationCommitOutcome) -> Self::Outcome;
}

/// A move-only program with an owned binding. Its immutable inner program is
/// available to the commit entrance for admission checks.
pub struct GovernanceLifecycleProgram<K: GovernanceLifecycleKind, S, O, I, E> {
    program: WorthQueryApplicationEffectProgram<S, O, I, E>,
    binding: K::Binding,
}

impl<K: GovernanceLifecycleKind, S, O, I, E> GovernanceLifecycleProgram<K, S, O, I, E> {
    pub fn governance_admission(&self) -> &WorthQueryAdmittedApplicationOperation<S, O, I, E> {
        &self.program.read_set.admission
    }

    /// Only the generic governance entrance may take the sealed program apart.
    pub fn into_governance_commit_parts(
        self,
    ) -> (WorthQueryApplicationEffectProgram<S, O, I, E>, K::Binding) {
        (self.program, self.binding)
    }

    #[doc(hidden)]
    pub fn forge_installed_seal_for_test(
        &mut self,
        donor: worth_query_installation::facade::InstalledOperationView<'_>,
    ) {
        self.program.forge_installed_seal_for_test(donor);
    }
}

/// The ordered base effects and the installed terminal emission, if any.
pub struct GovernanceEffects<'a> {
    effects: Vec<WorthQueryApplicationRealizedEffect>,
    base_count: usize,
    emission: Option<&'a DerivedApplicationCapabilityLifecycleEffect>,
}

impl<'a> GovernanceEffects<'a> {
    pub(super) fn new(
        effects: Vec<WorthQueryApplicationRealizedEffect>,
        base_count: usize,
        emission: Option<&'a DerivedApplicationCapabilityLifecycleEffect>,
    ) -> Self {
        Self {
            effects,
            base_count,
            emission,
        }
    }

    fn lower(
        self,
        subject: &str,
        mismatch: WorthQueryApplicationAttemptDenialKind,
    ) -> Result<Vec<WorthQueryApplicationRealizedEffect>, WorthQueryApplicationAttemptDenial> {
        let Self {
            mut effects,
            base_count,
            emission,
        } = self;
        let expected_count = effects.len();
        append_lifecycle_emission(&mut effects, emission, subject)?;
        if expected_count == base_count
            && effects.get(..base_count).is_some_and(|base| {
                lifecycle_effects_are_exact(&effects, base, base_count, emission)
            })
        {
            Ok(effects)
        } else {
            Err(denial(mismatch, subject))
        }
    }
}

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
    pub(super) fn materialize_governance<'a, K: GovernanceLifecycleKind, Entity: 'a>(
        mut self,
        target: K::Target<'a, Schema, Entity>,
    ) -> Result<
        GovernanceLifecycleProgram<K, Schema, Operation, Input, Scope>,
        WorthQueryApplicationAttemptDenial,
    >
    where
        Schema: 'a,
    {
        let binding = K::take_binding(&mut self.admission)
            .ok_or_else(|| denial(K::REQUIRED, self.admission.operation()))?;
        let expected = K::expected_effects(&binding, &self, target)?;
        let effects = expected.lower(self.admission.operation(), K::MISMATCH)?;
        Ok(GovernanceLifecycleProgram {
            program: self.materialize_governance_program(effects),
            binding,
        })
    }

    fn materialize_governance_program(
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
