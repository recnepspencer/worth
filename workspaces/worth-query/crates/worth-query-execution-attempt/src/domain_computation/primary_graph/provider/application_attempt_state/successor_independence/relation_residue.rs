//! Compare uncertified relation effects across the two raw applied images.
use super::{Denial, ObservedFact as Fact};

pub(super) fn uncovered_residue_equal(
    overlay: &worth_relational::facade::mvcc::RelationalCoupledChainOverlay,
    runtime: &worth_relational::facade::runtime::RelationalRuntime,
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    snapshot: &worth_relational::facade::snapshots::SnapshotHandle,
    applied: &worth_relational::facade::runtime::RelationalPinnedRead<
        worth_relational::facade::runtime::RelationalAppliedCandidateReadIdentity,
    >,
    fact: &Fact,
) -> Result<bool, Denial> {
    use crate::domain_computation::primary_graph::application_attempt::fact::image::FactReadImage;
    let image = |applied| FactReadImage {
        runtime,
        before: snapshot,
        applied: Some(applied),
    };
    let (current, head) = (image(applied), image(overlay.head_pre_pin()));
    Ok(match fact {
        Fact::Relation {
            relation_kind,
            from,
            to,
            ..
        } if overlay.covers(*from) || overlay.covers(*to) => {
            let residue = |image: &FactReadImage<'_>| -> Result<Vec<_>, Denial> {
                let mut list = image.relations(execution, *relation_kind, *from, *to)?;
                list.retain(|id| !overlay.covers_relation(*id));
                Ok(list)
            };
            residue(&current)? == residue(&head)?
        }
        Fact::Adjacency {
            relation_kind,
            anchor,
            direction,
            maximum_work_units,
            ..
        } => {
            let anchored = overlay.covers(*anchor);
            let residue = |image: &FactReadImage<'_>| -> Result<Option<Vec<_>>, Denial> {
                let list = image.adjacency(
                    execution,
                    *relation_kind,
                    *anchor,
                    *direction,
                    *maximum_work_units,
                )?;
                Ok(list.map(|mut list| {
                    list.retain(|relation| {
                        !overlay.covers_relation(relation.relation_id)
                            && (anchored
                                || overlay.covers(relation.from)
                                || overlay.covers(relation.to))
                    });
                    list
                }))
            };
            match (residue(&current)?, residue(&head)?) {
                (Some(current), Some(head)) => current == head,
                _ => false,
            }
        }
        // No chain record on the list: nothing a chain delete could reach.
        _ => true,
    })
}
