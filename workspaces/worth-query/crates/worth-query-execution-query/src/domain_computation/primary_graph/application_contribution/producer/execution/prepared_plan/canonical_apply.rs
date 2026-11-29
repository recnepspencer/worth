//! The consuming cursor is the only door to prepared producer application.
use super::*;
use worth_proof::CanonicalUniqueVec;

use crate::domain_computation::primary_graph::application_contribution::QueryRequestExecution;

pub struct CanonicalApplyCursor<
    'owner,
    Key,
    Value,
    Stop,
> {
    basis: Option<&'owner worth_relational::facade::runtime::PositionedRelationalSnapshot>,
    keys: CanonicalUniqueVec<Key>,
    slots: Vec<(
        OwnerPlan<'owner, Value, Stop>,
        Result<
            crate::domain_computation::primary_graph::application_contribution::computation::wave_dispatch::ComputedMember,
            crate::domain_computation::primary_graph::WorthQueryAdvancementDenial,
        >,
    )>,
}

impl<'owner, Key, Value, Stop> CanonicalApplyCursor<'owner, Key, Value, Stop> {
    pub fn compute_admitted(
        wave: crate::domain_computation::primary_graph::application_output_demand::AdmittedRequiredWave<'owner, Key, OwnerPlan<'owner, Value, Stop>>,
        execution: &QueryRequestExecution<'_>,
    ) -> Self {
        let (basis, keys, plans) = wave.into_parts();
        let mut cursor = Self::compute(keys, plans, execution);
        cursor.basis = Some(basis);
        cursor
    }

    fn compute(
        keys: CanonicalUniqueVec<Key>,
        mut plans: Vec<OwnerPlan<'owner, Value, Stop>>,
        execution: &QueryRequestExecution<'_>,
    ) -> Self {
        assert_eq!(
            keys.as_slice().len(),
            plans.len(),
            "one aligned slot per admitted member"
        );
        let members = plans
            .iter_mut()
            .map(
                |plan| super::super::super::super::computation::wave_dispatch::PreparedMember {
                    requests: std::mem::take(&mut plan.requests),
                },
            )
            .collect();
        let computed =
            super::super::super::super::computation::wave_dispatch::dispatch(execution, members);
        let slots = plans.into_iter().zip(computed).collect();
        Self {
            basis: None,
            keys,
            slots,
        }
    }

    /// The owner classifies each completion: holding a queued failure continues
    /// the cursor. A caller failure or request stop drops the inaccessible suffix.
    pub fn apply(
        self,

        mut published: impl FnMut(Key, Result<Value, Stop>) -> Result<(), Stop>,
        refused: impl FnOnce(
            Key,
            crate::domain_computation::primary_graph::WorthQueryAdvancementDenial,
        ) -> Stop,
    ) -> Result<(), Stop> {
        let Self {
            basis: _basis,
            keys,
            slots,
        } = self;
        for (key, (plan, computed)) in keys.into_keys().into_iter().zip(slots) {
            let computed = match computed {
                Ok(computed) => computed,
                Err(denial) => return Err(refused(key, denial)),
            };
            let outcome = computed.finish(|slots| (plan.complete)(slots));
            published(key, outcome)?;
        }
        Ok(())
    }
}

pub fn run_one(
    plan: ProducerExecutionPlan<'_>,
    execution: &QueryRequestExecution<'_>,
) -> Result<ProducerExecutionOutcome, ProducerExecutionStop> {
    let keys = CanonicalUniqueVec::try_from_sorted_unique(vec![()])
        .unwrap_or_else(|_| unreachable!("the singleton key is canonical"));
    let cursor = CanonicalApplyCursor::compute(keys, vec![plan], execution);
    let mut outcome = None;
    cursor.apply(
        |(), applied| {
            outcome = Some(applied?);
            Ok(())
        },
        |(), denial| {
            ProducerExecutionStop::ExecutionStopped(
                super::super::WorthQueryOutputDemandDenial::new(
                    super::super::WorthQueryOutputDemandDenialKind::ExecutionRequest(denial),
                    format!("member compute refused: {denial}"),
                ),
            )
        },
    )?;
    Ok(outcome.expect("the singleton cursor applied its one slot"))
}

mod court_doors_for_test {
    use super::*;

    impl<'owner, Key, Value, Stop> CanonicalApplyCursor<'owner, Key, Value, Stop> {
        #[doc(hidden)]
        pub fn slots_for_test(&self) -> &Vec<(
            OwnerPlan<'owner, Value, Stop>,
            Result<
                crate::domain_computation::primary_graph::application_contribution::computation::wave_dispatch::ComputedMember,
                crate::domain_computation::primary_graph::WorthQueryAdvancementDenial,
            >,
        )>{
            &self.slots
        }
    }

    impl<'owner, Key, Value, Stop> CanonicalApplyCursor<'owner, Key, Value, Stop> {
        #[doc(hidden)]
        pub fn apply_for_test(
            self,
            published: impl FnMut(Key, Result<Value, Stop>) -> Result<(), Stop>,
            refused: impl FnOnce(
                Key,
                crate::domain_computation::primary_graph::WorthQueryAdvancementDenial,
            ) -> Stop,
        ) -> Result<(), Stop> {
            Self::apply(self, published, refused)
        }
    }

    impl<'owner, Key, Value, Stop> CanonicalApplyCursor<'owner, Key, Value, Stop> {
        #[doc(hidden)]
        pub fn compute_for_test(
            keys: CanonicalUniqueVec<Key>,
            plans: Vec<OwnerPlan<'owner, Value, Stop>>,
            execution: &QueryRequestExecution<'_>,
        ) -> Self {
            Self::compute(keys, plans, execution)
        }
    }
}
