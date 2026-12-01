//! Native carriers a source's lineage choice may displace on the target.

use std::collections::BTreeSet;

use worth_execution::ExecutionRequest;
use worth_relational::facade::lineage::LineageRecordTarget;
use worth_relational::facade::runtime::RelationalRuntime;
use worth_runtime_world::facade::ProductBranchObservation;

use super::super::regions::{MergeRegions, TouchedRecords};
use super::super::WorthQueryBranchMergeDenial as Denial;
use super::history::{records, NamingHistory, Transition};

/// Returns whether the source also changed a group partition. A record reach
/// cannot authorize group-only membership changes by itself.
pub(in super::super) fn expand_source_reach(
    runtime: &RelationalRuntime,
    execution: &ExecutionRequest<'_, '_>,
    (target, source): (&ProductBranchObservation, &ProductBranchObservation),
    regions: &MergeRegions,
    touched: &mut TouchedRecords,
) -> Result<bool, Denial> {
    let history = NamingHistory { runtime, execution };
    let candidates = records(touched).collect();
    let source = history.names(
        source.basis().relational_basis(),
        &candidates,
        &BTreeSet::new(),
    )?;
    let keys = source.births.keys().copied().collect();
    let target_names = history.names(target.basis().relational_basis(), &candidates, &keys)?;
    let (source_transitions, groups) = history.deltas(regions.source_ranges())?;
    let (target_transitions, _) = history.deltas(regions.target_ranges())?;
    let named: BTreeSet<_> = source_transitions
        .iter()
        .flat_map(|transition| &transition.parents)
        .map(|binding| binding.name)
        .chain(keys)
        .collect();
    let displaced = target_transitions
        .iter()
        .filter(|transition| {
            transition
                .parents
                .iter()
                .any(|parent| candidates.contains(&parent.record) || named.contains(&parent.name))
        })
        .flat_map(Transition::records);
    for record in target_names.live.into_values().chain(displaced) {
        match record {
            LineageRecordTarget::Entity(id) => {
                touched.entities.insert(id);
            }
            LineageRecordTarget::Relation(id) => {
                touched.relations.insert(id);
            }
        }
    }
    Ok(!groups.is_empty())
}
