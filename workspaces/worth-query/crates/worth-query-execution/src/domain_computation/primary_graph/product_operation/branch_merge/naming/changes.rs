//! Full-product naming change summaries and their selected observations.

use std::collections::BTreeSet;

use worth_relational::facade::lineage::{LineageRecordTarget, PersistentNameKey as Key};
use worth_runtime_world::facade::ProductBranchObservation;

use super::super::change::{WorthQueryNamingChange as Naming, WorthQuerySemanticChange as Change};
use super::super::derived_touches::DerivedTouches;
use super::super::diff::DiffBasis;
use super::super::regions::{MergeRegions, TouchedRecords};
use super::super::WorthQueryBranchMergeDenial as Denial;
use super::history::{records, NamingHistory, Transition};

pub(in super::super) fn diff_naming(
    basis: &DiffBasis<'_>,
    regions: &MergeRegions,
    touched: &TouchedRecords,
    (from, to): (&ProductBranchObservation, &ProductBranchObservation),
    changes: &mut Vec<Change>,
) -> Result<(), Denial> {
    // A diff sets nothing aside: it reports what each commit did.
    let history = NamingHistory {
        runtime: basis.runtime,
        execution: basis.execution,
        derived: DerivedTouches::Refused,
    };
    let (mut before, mut groups) = history.deltas(regions.target_ranges())?;
    let (mut after, new_groups) = history.deltas(regions.source_ranges())?;
    groups.extend(new_groups);
    let candidates: BTreeSet<_> = records(touched)
        .chain(before.iter().chain(&after).flat_map(Transition::records))
        .collect();
    let names = |head: &ProductBranchObservation| {
        history.names(
            head.basis().relational_basis(),
            &candidates,
            &BTreeSet::new(),
        )
    };
    let (from_names, to_names) = (names(from)?, names(to)?);
    let keys: BTreeSet<_> = from_names
        .live
        .keys()
        .chain(to_names.live.keys())
        .copied()
        .collect();
    for key in keys {
        changes.extend(changed(
            key,
            from_names.live.get(&key).copied(),
            to_names.live.get(&key).copied(),
        ));
    }
    before.retain(|transition| super::applied(&from_names, transition));
    after.retain(|transition| super::applied(&to_names, transition));
    changes.extend(after.difference(&before).flat_map(moved));
    changes.extend(
        groups
            .difference(
                history,
                (
                    from.basis().relational_basis(),
                    to.basis().relational_basis(),
                ),
            )?
            .into_iter()
            .map(|name| Change::Naming {
                name,
                change: Naming::GroupRepartitioned,
            }),
    );
    Ok(())
}

pub(super) fn changed(
    name: Key,
    before: Option<LineageRecordTarget>,
    after: Option<LineageRecordTarget>,
) -> Option<Change> {
    let change = match (before, after) {
        _ if before == after => return None,
        (None, Some(_)) => Naming::Bound,
        (Some(_), None) => Naming::Ended,
        _ => Naming::Rebound,
    };
    Some(Change::Naming { name, change })
}

pub(super) fn moved(transition: &Transition) -> Vec<Change> {
    if let [parent] = transition.parents.as_slice() {
        let mut successors: Vec<Key> = transition
            .successors
            .iter()
            .map(|child| child.name)
            .collect();
        successors.sort_unstable();
        return vec![Change::Naming {
            name: parent.name,
            change: Naming::SplitInto { successors },
        }];
    }
    let ancestor = transition.successors[0].name;
    transition
        .parents
        .iter()
        .filter(|parent| parent.name != ancestor)
        .map(|parent| Change::Naming {
            name: parent.name,
            change: Naming::MergedInto {
                successor: ancestor,
            },
        })
        .collect()
}
