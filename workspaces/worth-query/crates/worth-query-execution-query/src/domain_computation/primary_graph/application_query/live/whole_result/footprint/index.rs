//! Native posting addresses select retained facts for exact snapshot checks.
use std::collections::{BTreeMap, BTreeSet};

use worth_query_execution_lineage::facade::primary_graph::output_lineage::invalidation::{
    fact_key::FactPostingKey, fact_keys, touch_keys,
};

use super::*;

pub(super) struct LiveFactIndex {
    postings: BTreeMap<FactPostingKey, Vec<usize>>,
    unkeyed: Vec<usize>,
}

pub(super) struct SelectedFacts {
    ordinals: BTreeSet<usize>,
    _allocation: Arc<SourceFactsAllocation>,
}

impl SelectedFacts {
    pub(super) fn ordinals(&self) -> &BTreeSet<usize> {
        &self.ordinals
    }
}

impl LiveFactIndex {
    pub(super) fn capture(
        execution: &ExecutionRequest<'_, '_>,
        request: &WorthQueryRequestScope,
        allocation: &SourceFactsAllocation,
        facts: &[Fact],
    ) -> Result<Self, FootprintStop> {
        let mut index = Self {
            postings: BTreeMap::new(),
            unkeyed: Vec::new(),
        };
        for (ordinal, fact) in facts.iter().enumerate() {
            check_interruption(request)?;
            SourceFactsAllocation::work(execution, 1).map_err(map_cause)?;
            match fact_keys::visit(fact, |key| {
                SourceFactsAllocation::work(execution, 1).map_err(map_cause)?;
                allocation
                    .claim(
                        execution,
                        (size_of::<FactPostingKey>() + 6 * size_of::<usize>()) as u64,
                    )
                    .map_err(map_cause)?;
                index.postings.entry(key).or_default().push(ordinal);
                Ok(())
            }) {
                Ok(()) => {}
                Err(fact_keys::FactKeyProjectionStop::Admission(stop)) => return Err(stop),
                Err(fact_keys::FactKeyProjectionStop::FullVerificationRequired(_)) => {
                    allocation
                        .claim_slice::<usize>(execution, 2)
                        .map_err(map_cause)?;
                    index.unkeyed.push(ordinal);
                }
            }
        }
        Ok(index)
    }

    pub(super) fn select(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        request: &WorthQueryRequestScope,
        envelope: Option<&CanonicalCommitEnvelope>,
    ) -> Result<Option<SelectedFacts>, FootprintStop> {
        let Some(envelope) = envelope else {
            return Ok(None);
        };
        let Some(touches) = envelope.descriptive_touches().exact_touches() else {
            return Ok(None);
        };
        let scratch = SourceFactsAllocation::open(execution).map_err(map_cause)?;
        let mut selected = BTreeSet::new();
        let mut add = |ordinal| {
            SourceFactsAllocation::work(execution, 1).map_err(map_cause)?;
            if !selected.contains(&ordinal) {
                scratch
                    .claim_slice::<usize>(execution, 4)
                    .map_err(map_cause)?;
                selected.insert(ordinal);
            }
            Ok(())
        };
        for &ordinal in &self.unkeyed {
            add(ordinal)?;
        }
        let mut select = |key| {
            check_interruption(request)?;
            SourceFactsAllocation::work(execution, 1).map_err(map_cause)?;
            if let Some(ordinals) = self.postings.get(&key) {
                for &ordinal in ordinals {
                    add(ordinal)?;
                }
            }
            Ok(())
        };
        for touch in touches {
            touch_keys::visit(touch, &mut select)?;
        }
        for event in envelope.lineage_events() {
            touch_keys::visit_lineage(event, &mut select)?;
        }
        Ok(Some(SelectedFacts {
            ordinals: selected,
            _allocation: scratch,
        }))
    }
}
