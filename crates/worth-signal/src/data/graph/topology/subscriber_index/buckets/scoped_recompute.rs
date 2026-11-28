use std::collections::BTreeSet;

use crate::data::aspect::Aspect;
use crate::data::error::SignalError;
use crate::data::graph::SignalGraph;
use crate::data::handle::NodeId;
use crate::data::output::{ChangedRegion, PartitionSubscription, ScopeCoverage};
use crate::data::proof::invalidation::output_commit::{ProducedAspectChange, ScopePrecision};
use crate::logic::evaluation::EvaluationWork;

impl SignalGraph {
    /// Additional logical storage of the scope interner for these subscriptions.
    /// Each segment has an owned string in the index and the reverse lookup.
    pub fn scope_interning_growth(&self, scopes: &[PartitionSubscription]) -> Option<usize> {
        let interner = self.observation.partition_interner();
        let new_segments = scopes
            .iter()
            .flat_map(|scope| scope.path().segments())
            .filter(|segment| !interner.contains_segment(segment))
            .collect::<BTreeSet<_>>();
        new_segments.into_iter().try_fold(0usize, |bytes, segment| {
            let charge = segment
                .len()
                .checked_add(std::mem::size_of::<String>() + 64)?;
            bytes.checked_add(charge.checked_mul(2)?)
        })
    }

    /// Resolve the consumers of externally observed changes against Signal's
    /// installed subscription topology. The caller supplies the work cutoff.
    /// This leaves node and output currentness unchanged.
    pub fn scoped_recompute_targets(
        &self,
        source: NodeId,
        aspect: Aspect,
        regions: impl IntoIterator<Item = ChangedRegion>,
        checkpoint: &mut impl FnMut(usize) -> Result<(), SignalError>,
    ) -> Result<BTreeSet<NodeId>, SignalError> {
        self.validate_handle(source)?;
        let index = &self.topology.reverse_subscriptions;
        if !index.is_valid() {
            return Err(SignalError::internal(
                "reverse subscription index requires authority rebuild",
            ));
        }
        let interner = self.observation.partition_interner();
        let mut work = EvaluationWork::RequestCheckpoint(checkpoint);
        let mut targets = BTreeSet::new();
        for region in regions {
            work.reserve(Some(1))?;
            let scope = match region.coverage() {
                ScopeCoverage::Exact => PartitionSubscription::exact(region.path().clone()),
                ScopeCoverage::Subtree => PartitionSubscription::subtree(region.path().clone()),
            };
            let change = ProducedAspectChange {
                aspect,
                previous_version: 0,
                committed_version: 0,
                changed_scopes: crate::data::proof::PartitionScopeSet::new([scope]),
            };
            let matching = super::discovery::query_reverse_subscriptions_readonly(
                index,
                interner,
                source,
                &change,
                ScopePrecision::ExactAspectScopes,
                &mut work,
            )?;
            work.reserve(Some(matching.candidates.len()))?;
            targets.extend(matching.candidates);
        }
        Ok(targets)
    }
}
