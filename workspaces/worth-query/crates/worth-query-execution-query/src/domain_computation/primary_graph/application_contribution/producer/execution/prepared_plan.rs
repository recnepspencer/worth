//! Sealed computes travel; producer completion and publication stay on the owner.
pub mod canonical_apply;
use super::*;
use crate::domain_computation::primary_graph::application_contribution::computation::prepared_request::ComputedSlot;
use crate::domain_computation::primary_graph::application_contribution::computation::prepared_request::PreparedCompute;

pub type ProducerExecutionPlan<'owner> =
    OwnerPlan<'owner, ProducerExecutionOutcome, ProducerExecutionStop>;

type OwnerCallback<'owner, Value, Stop> =
    Box<dyn FnOnce(Vec<ComputedSlot>) -> Result<Value, Stop> + 'owner>;

pub struct OwnerPlan<'owner, Value, Stop> {
    requests: Vec<PreparedCompute>,

    inputs: Option<
        crate::domain_computation::primary_graph::application_output_demand::PreparedRequiredInputs,
    >,
    complete: OwnerCallback<'owner, Value, Stop>,
}

/// The consuming cursor owns completion before successor custody. Discarding
/// a suffix closes its running claim before releasing the successor interest.
pub struct OwnerCompletion<'owner, Value, Stop, Custody> {
    slots: Vec<ComputedSlot>,
    complete: Option<OwnerCallback<'owner, Value, Stop>>,
    custody: Custody,
}
impl<Value, Stop, Custody> OwnerCompletion<'_, Value, Stop, Custody> {
    fn with_slots(mut self, slots: Vec<ComputedSlot>) -> Self {
        assert!(self.slots.is_empty(), "completion receives its slots once");
        self.slots = slots;
        self
    }

    pub fn finish(mut self) -> (Result<Value, Stop>, Custody) {
        // Keep custody in self while completion runs: on an unwind the running
        // claim in the callback closes before self releases its interest.
        let complete = self.complete.take().expect("completion is consumed once");
        let outcome = complete(std::mem::take(&mut self.slots));
        (outcome, self.custody)
    }
}

impl<'owner, Value: 'owner, Stop: 'owner> OwnerPlan<'owner, Value, Stop> {
    pub fn immediate(outcome: Result<Value, Stop>) -> Self {
        Self::new(Vec::new(), move |slots| {
            assert!(
                slots.is_empty(),
                "an immediate owner plan has no compute slots"
            );
            outcome
        })
    }
    pub fn new(
        requests: Vec<PreparedCompute>,
        complete: impl FnOnce(Vec<ComputedSlot>) -> Result<Value, Stop> + 'owner,
    ) -> Self {
        Self {
            requests,

            inputs: None,
            complete: Box::new(complete),
        }
    }

    pub fn prepared_inputs(&self) -> Option<&crate::domain_computation::primary_graph::application_output_demand::PreparedRequiredInputs>{
        self.inputs.as_ref()
    }
    pub fn has_compute(&self) -> bool {
        !self.requests.is_empty()
    }

    pub fn with_inputs(
        mut self,
        inputs: crate::domain_computation::primary_graph::application_output_demand::PreparedRequiredInputs,
    ) -> Self {
        self.inputs = Some(inputs);
        self
    }

    /// Align owner completion with its successor custody until canonical apply.
    /// Discarding a plan closes its invocation before releasing its replacement.
    pub fn complete_with<Next: 'owner, NextStop: 'owner, Custody: 'owner>(
        self,
        custody: Custody,
        apply: impl FnOnce(OwnerCompletion<'owner, Value, Stop, Custody>) -> Result<Next, NextStop>
            + 'owner,
    ) -> OwnerPlan<'owner, Next, NextStop> {
        let Self {
            requests,

            inputs,
            complete,
        } = self;
        let completion = OwnerCompletion {
            slots: Vec::new(),
            complete: Some(complete),
            custody,
        };
        let mut plan = OwnerPlan::new(requests, move |slots| apply(completion.with_slots(slots)));
        plan.inputs = inputs;
        plan
    }

    pub fn map_result<Next: 'owner, NextStop: 'owner>(
        self,
        finish: impl FnOnce(Result<Value, Stop>) -> Result<Next, NextStop> + 'owner,
    ) -> OwnerPlan<'owner, Next, NextStop> {
        let Self {
            requests,

            inputs,
            complete,
        } = self;
        let mut plan = OwnerPlan::new(requests, move |slots| finish(complete(slots)));
        plan.inputs = inputs;
        plan
    }
}

impl<Value, Stop>
    crate::domain_computation::primary_graph::application_output_demand::registry::required_work::wave_admission::PreparedWavePlan
    for OwnerPlan<'_, Value, Stop>
{
    fn prepared_inputs(
        &self,
    ) -> Option<
        &crate::domain_computation::primary_graph::application_output_demand::PreparedRequiredInputs,
    > {
        self.inputs.as_ref()
    }

    fn has_compute(&self) -> bool {
        !self.requests.is_empty()
    }
}

#[cfg(test)]
mod completion_custody;

mod court_doors_for_test {
    use super::*;

    impl<'owner, Value: 'owner, Stop: 'owner> OwnerPlan<'owner, Value, Stop> {
        #[doc(hidden)]
        pub fn immediate_for_test(outcome: Result<Value, Stop>) -> Self {
            Self::immediate(outcome)
        }
    }

    impl<'owner, Value: 'owner, Stop: 'owner> OwnerPlan<'owner, Value, Stop> {
        #[doc(hidden)]
        pub fn new_for_test(
            requests: Vec<PreparedCompute>,
            complete: impl FnOnce(Vec<ComputedSlot>) -> Result<Value, Stop> + 'owner,
        ) -> Self {
            Self::new(requests, complete)
        }
    }

    impl<'owner, Value: 'owner, Stop: 'owner> OwnerPlan<'owner, Value, Stop> {
        #[doc(hidden)]
        pub fn with_inputs_for_test(
            self,
            inputs: crate::domain_computation::primary_graph::application_output_demand::PreparedRequiredInputs,
        ) -> Self {
            Self::with_inputs(self, inputs)
        }
    }
}
