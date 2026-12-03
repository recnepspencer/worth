//! Project canonical group reads into the existing aggregate read vocabulary.
use super::super::{AggregateGroupMembers, AggregateLineageEvent, AggregateLineageKind};
use super::*;
use crate::contracts::aggregate_identity::group_lineage::{
    AggregateGroupHistory, AggregateGroupLineageEvent as Event,
};
use crate::contracts::history::data::coordinates::CommitId;
use std::collections::BTreeSet;
use worth_foundational::facade::AggregateIdentity;

/// Complete selected group and its incident canonical lineage.
pub struct NamedAggregateRead {
    pub identity: AggregateIdentity,
    pub members: AggregateGroupMembers,
    pub history: AggregateGroupHistory,
}

pub enum NamedAggregateLookupDenial {
    MemberUnavailable,
    IdentityUnavailable,
    PublicationRequired,
    Read(Cause),
}

impl From<Cause> for NamedAggregateLookupDenial {
    fn from(cause: Cause) -> Self {
        Self::Read(cause)
    }
}

pub(super) fn read(
    definition: AggregateDefinitionIdentity,
    selected: Result<NamedAggregateRead, NamedAggregateLookupDenial>,
    work: &mut funding::AggregateWork<'_, '_, '_, '_>,
) -> BuildResult<result::Value> {
    let selected = require(selected, work)?;
    let mut members = BTreeSet::new();
    for (_, member) in selected.members.iter() {
        work.checkpoint(1)?;
        work.retain(extent::tree_entry::<NativeMemberKey, ()>())?;
        members.insert(member.carrier.clone());
    }
    Ok(result::Value {
        definition,
        identity: selected.identity,
        members,
        witness: None,
        walk: None,
        lineage: edges(selected.history.events, work)?,
    })
}

pub(super) fn lineage(
    definition: AggregateDefinitionIdentity,
    identity: AggregateIdentity,
    read: impl Fn(AggregateIdentity) -> Result<AggregateGroupHistory, NamedAggregateLookupDenial>,
    work: &mut funding::AggregateWork<'_, '_, '_, '_>,
) -> BuildResult<lineage::Value> {
    let initial = require(read(identity), work)?;
    let incident = edges(initial.events, work)?;
    let mut result = lineage::Value {
        definition,
        identity,
        retired: initial.retired,
        incident,
        steps: Vec::new(),
        latest: None,
    };
    let mut current = identity;
    let mut retired = initial.retired;
    let mut events = &result.incident;
    let mut subsequent;
    let mut seen = BTreeSet::new();
    while let Some(at) = retired {
        work.retain(extent::tree_entry::<AggregateIdentity, ()>())?;
        if !seen.insert(current) {
            return work.invalid(PlanDenial::LineageCycle);
        }
        let Some(edge) = events.iter().find(|edge| {
            edge.kind == AggregateLineageKind::MergedInto
                && edge.from == current
                && edge.occurrence == at
        }) else {
            return Ok(result);
        };
        work.retain(extent::vector_entry::<AggregateLineageEvent>())?;
        result.steps.push(*edge);
        current = edge.to;
        let next = require(read(current), work)?;
        retired = next.retired;
        subsequent = edges(next.events, work)?;
        events = &subsequent;
    }
    result.latest = Some(current);
    Ok(result)
}

fn require<T>(
    value: Result<T, NamedAggregateLookupDenial>,
    work: &funding::AggregateWork<'_, '_, '_, '_>,
) -> BuildResult<T> {
    match value {
        Ok(value) => Ok(value),
        Err(denial) => work.invalid(match denial {
            NamedAggregateLookupDenial::MemberUnavailable => PlanDenial::MemberUnavailable,
            NamedAggregateLookupDenial::IdentityUnavailable => PlanDenial::IdentityUnavailable,
            NamedAggregateLookupDenial::PublicationRequired => PlanDenial::PublicationRequired,
            NamedAggregateLookupDenial::Read(cause) => PlanDenial::Execution(cause),
        }),
    }
}

fn edges(
    events: Vec<(CommitId, Event)>,
    work: &mut funding::AggregateWork<'_, '_, '_, '_>,
) -> BuildResult<BTreeSet<AggregateLineageEvent>> {
    let mut edges = BTreeSet::new();
    for (occurrence, event) in events {
        work.checkpoint(1)?;
        if let Some(edge) = project_edge(occurrence, event) {
            work.retain(extent::tree_entry::<AggregateLineageEvent, ()>())?;
            edges.insert(edge);
        }
    }
    Ok(edges)
}

fn project_edge(occurrence: CommitId, event: Event) -> Option<AggregateLineageEvent> {
    let (kind, from, to) = match event {
        Event::SplitFrom { source, fragment } => {
            (AggregateLineageKind::SplitFrom, fragment, source)
        }
        Event::MergedInto { absorbed, keeper } => {
            (AggregateLineageKind::MergedInto, absorbed, keeper)
        }
        _ => return None,
    };
    Some(AggregateLineageEvent {
        occurrence,
        kind,
        from,
        to,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn split_points_to_source_and_merge_points_to_keeper() {
        let source = AggregateIdentity::from_bytes([1; 32]);
        let fragment = AggregateIdentity::from_bytes([2; 32]);
        let absorbed = AggregateIdentity::from_bytes([3; 32]);
        let split_at = CommitId(10);
        let merge_at = CommitId(11);

        assert_eq!(
            project_edge(split_at, Event::SplitFrom { source, fragment }),
            Some(AggregateLineageEvent {
                occurrence: split_at,
                kind: AggregateLineageKind::SplitFrom,
                from: fragment,
                to: source,
            })
        );
        assert_eq!(
            project_edge(
                merge_at,
                Event::MergedInto {
                    absorbed,
                    keeper: fragment,
                },
            ),
            Some(AggregateLineageEvent {
                occurrence: merge_at,
                kind: AggregateLineageKind::MergedInto,
                from: absorbed,
                to: fragment,
            })
        );
    }
}
