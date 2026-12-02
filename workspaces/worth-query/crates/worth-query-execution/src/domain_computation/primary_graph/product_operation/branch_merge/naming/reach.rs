//! Native carriers a source's lineage choice may displace on the target.

use std::collections::BTreeSet;

use worth_execution::ExecutionRequest;
use worth_relational::facade::lineage::LineageRecordTarget;
use worth_relational::facade::runtime::RelationalRuntime;
use worth_runtime_world::facade::ProductBranchObservation;

use super::super::derived_touches::DerivedTouches;
use super::super::regions::{MergeRegions, TouchedRecords};
use super::super::WorthQueryBranchMergeDenial as Denial;
use super::components::RecordLinks;
use super::history::{records, NamingHistory};

/// Returns whether the source also changed a group partition. A record reach
/// cannot authorize group-only membership changes by itself.
pub(in super::super) fn expand_source_reach(
    runtime: &RelationalRuntime,
    execution: &ExecutionRequest<'_, '_>,
    (target, source): (&ProductBranchObservation, &ProductBranchObservation),
    (regions, derived): (&MergeRegions, DerivedTouches<'_>),
    touched: &mut TouchedRecords,
) -> Result<bool, Denial> {
    let history = NamingHistory {
        runtime,
        execution,
        derived,
    };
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
    let mut seeds = candidates;
    seeds.extend(target_names.live.into_values());
    let mut named = keys;
    for transition in &source_transitions {
        seeds.extend(transition.records());
        named.extend(transition.bindings().map(|binding| binding.name));
    }
    let mut links = RecordLinks::default();
    for transition in &target_transitions {
        seeds.extend(
            transition
                .bindings()
                .filter(|binding| named.contains(&binding.name))
                .map(|binding| binding.record),
        );
        links.link(transition.records().collect());
    }
    for record in links.take_connected(seeds) {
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
