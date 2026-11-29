//! Signal routes exact delivered touch addresses to the original retained facts.
use std::collections::BTreeMap;
use std::hash::{DefaultHasher, Hash, Hasher};

use worth_query_execution_lineage::facade::primary_graph::output_lineage::invalidation::{
    fact_key::FactPostingKey, fact_keys, touch_keys,
};
use worth_runtime_bridge::facade::{
    BridgeScopedRecipe, BridgeScopedRecipeAddress, BridgeScopedRecipeOwner,
};
use worth_signal::facade::{ChangedRegion, PartitionSubscription, ScopePath, SignalError};

use super::*;

pub(super) struct LiveFactRecipe {
    recipe: BridgeScopedRecipe,
    owner: BridgeScopedRecipeOwner,
    ordinals: BTreeMap<BridgeScopedRecipeAddress, usize>,
    unkeyed: Vec<usize>,
}

pub(super) struct SelectedFacts {
    ordinals: Vec<usize>,
    _allocation: Arc<SourceFactsAllocation>,
}

impl SelectedFacts {
    pub(super) fn ordinals(&self) -> &[usize] {
        &self.ordinals
    }
}

// These addresses only select evidence to recheck. A hash collision can widen
// verification, while equal posting keys always reach the same Signal scope.
fn scope(key: FactPostingKey) -> ScopePath {
    let mut hasher = DefaultHasher::new();
    key.hash(&mut hasher);
    ScopePath::one(format!("query-fact:{:016x}", hasher.finish())).expect("valid digest scope")
}

impl LiveFactRecipe {
    pub(super) fn capture(
        execution: &ExecutionRequest<'_, '_>,
        request: &WorthQueryRequestScope,
        allocation: &SourceFactsAllocation,
        owner: BridgeScopedRecipeOwner,
        facts: &[Fact],
    ) -> Result<Self, FootprintStop> {
        let mut recipe = owner
            .attach_scoped_recipe()
            .map_err(|_| FootprintStop::Unavailable)?;
        let mut ordinals = BTreeMap::new();
        let mut unkeyed = Vec::new();
        let output = Arc::new(());
        for (ordinal, fact) in facts.iter().enumerate() {
            check_interruption(request)?;
            SourceFactsAllocation::work(execution, 1).map_err(map_cause)?;
            let mut subscriptions = Vec::new();
            match fact_keys::visit(fact, |key| {
                SourceFactsAllocation::work(execution, 1).map_err(map_cause)?;
                allocation.claim(execution, 384).map_err(map_cause)?;
                subscriptions.push(PartitionSubscription::exact(scope(key)));
                Ok(())
            }) {
                Ok(()) => {
                    let key = recipe
                        .insert(subscriptions, None, Arc::clone(&output))
                        .map_err(|_| FootprintStop::Unavailable)?;
                    ordinals.insert(key.address(), ordinal);
                }
                Err(fact_keys::FactKeyProjectionStop::Admission(stop)) => return Err(stop),
                Err(fact_keys::FactKeyProjectionStop::FullVerificationRequired(_)) => {
                    allocation
                        .claim_slice::<usize>(execution, 2)
                        .map_err(map_cause)?;
                    unkeyed.push(ordinal);
                }
            }
        }
        Ok(Self {
            recipe,
            owner,
            ordinals,
            unkeyed,
        })
    }

    pub(super) fn owner(&self) -> BridgeScopedRecipeOwner {
        self.owner.clone()
    }

    pub(super) fn select(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        request: &WorthQueryRequestScope,
        publication: Option<&CommitResult>,
        after: Option<PatchStreamPosition>,
    ) -> Result<Option<SelectedFacts>, FootprintStop> {
        let Some(publication) = publication else {
            return Ok(None);
        };
        let envelope = publication.envelope();
        let Some(touches) = envelope.descriptive_touches().exact_touches() else {
            return Ok(None);
        };
        let scratch = SourceFactsAllocation::open(execution).map_err(map_cause)?;
        let mut regions = Vec::new();
        let mut lower = |key| {
            check_interruption(request)?;
            SourceFactsAllocation::work(execution, 1).map_err(map_cause)?;
            scratch
                .claim(execution, 2 * size_of::<ChangedRegion>() as u64 + 128)
                .map_err(map_cause)?;
            regions.push(ChangedRegion::exact(scope(key)));
            Ok(())
        };
        for touch in touches {
            touch_keys::visit(touch, &mut lower)?;
        }
        for event in envelope.lineage_events() {
            touch_keys::visit_lineage(event, &mut lower)?;
        }
        let mut denial = None;
        let matched = self
            .recipe
            .prepare_publication(publication, after, regions, |work| {
                check_interruption(request)
                    .and_then(|()| {
                        SourceFactsAllocation::work(execution, work as u64).map_err(map_cause)
                    })
                    .map_err(|stop| {
                        denial = Some(stop);
                        SignalError::invalid_input("whole-result touch admission stopped")
                    })
            })
            .map_err(|_| denial.unwrap_or(FootprintStop::Unavailable))?;
        let Some(matched) = matched else {
            return Ok(None);
        };
        let mut ordinals = Vec::new();
        for ordinal in self
            .unkeyed
            .iter()
            .copied()
            .chain(matched.addresses().map(|key| self.ordinals[&key]))
        {
            scratch
                .claim_slice::<usize>(execution, 2)
                .map_err(map_cause)?;
            ordinals.push(ordinal);
        }
        ordinals.sort_unstable();
        Ok(Some(SelectedFacts {
            ordinals,
            _allocation: scratch,
        }))
    }
}
