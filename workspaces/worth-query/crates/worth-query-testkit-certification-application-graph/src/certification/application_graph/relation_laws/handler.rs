//! Decision authority, then native link authoring; no application law evaluator.
pub use super::{operation::*, schema::*};
pub use std::collections::BTreeSet;
pub use worth_query_host::facade::primary_graph::*;

pub struct Handler;
impl<L: LawPolicy> OperationHandler<GraphSchema<L>, EditBinding<L>> for Handler {
    fn declared_durable_capabilities(
    ) -> Option<&'static [worth_query_host::facade::primary_graph::WorthQueryOperationDurableCapability]> {
        Some(&[worth_query_host::facade::primary_graph::WorthQueryOperationDurableCapability::RelationalMutation])
    }

    fn decide(
        &self,
        input: &EdgeEdit,
        reader: &mut DecisionReader<'_, '_, '_, GraphSchema<L>, EditBinding<L>>,
    ) -> Result<Targets<L>, HandlerFailure<GraphDenial>> {
        let mut targets = Targets {
            added: Vec::new(),
            removed: Vec::new(),
        };
        let mut removal_commands = BTreeSet::new();
        for (remove, edges) in [(false, &input.edges), (true, &input.removals)] {
            for &(source, target) in edges {
                if remove && !removal_commands.insert((source, target)) {
                    continue;
                }
                let source = match reader.resolve_entity(node_key::<GraphSchema<L>>(), source) {
                    Ok(value) => value,
                    Err(error) => return Err(HandlerFailure::Execution(error)),
                };
                let target = match reader.resolve_entity(node_key::<GraphSchema<L>>(), target) {
                    Ok(value) => value,
                    Err(error) => return Err(HandlerFailure::Execution(error)),
                };
                if remove {
                    match reader.relations_from(precedes::<GraphSchema<L>>(), &source) {
                        Ok(edges) if edges.iter().any(|edge| edge.to() == &target) => {}
                        Ok(_) => continue,
                        Err(error) => {
                            return Err(HandlerFailure::Execution(HandlerExecutionDenial::new(
                                error,
                            )))
                        }
                    }
                }
                let source = match reader.mutation_target(&source) {
                    Ok(value) => value,
                    Err(error) => return Err(HandlerFailure::Execution(error)),
                };
                let target = match reader.mutation_target(&target) {
                    Ok(value) => value,
                    Err(error) => return Err(HandlerFailure::Execution(error)),
                };
                if remove {
                    targets.removed.push((source, target));
                } else {
                    targets.added.push((source, target));
                }
            }
        }
        Ok(targets)
    }
    fn build_candidate(
        &self,
        input: &EdgeEdit,
        targets: Targets<L>,
        writer: &mut CandidateWriter<'_, GraphSchema<L>, EditBinding<L>>,
    ) -> Result<Edited, HandlerFailure<GraphDenial>> {
        match write_edges(input, targets, writer) {
            Ok(()) => Ok(Edited),
            Err(error) => Err(HandlerFailure::Execution(HandlerExecutionDenial::new(error))),
        }
    }
}

pub fn write_edges<L: LawPolicy>(
    input: &EdgeEdit,
    targets: Targets<L>,
    writer: &mut CandidateWriter<'_, GraphSchema<L>, EditBinding<L>>,
) -> Result<(), WorthQueryApplicationAttemptDenial> {
    for (remove, edges) in [(true, targets.removed), (false, targets.added)] {
        for (index, (source, target)) in edges.into_iter().enumerate() {
            let source = writer.projected_entity(&source)?;
            let target = writer.projected_entity(&target)?;
            if remove {
                writer.unlink(precedes::<GraphSchema<L>>(), &source, &target)?;
            } else {
                writer.link(
                    precedes::<GraphSchema<L>>(),
                    format!("edge-{}-{index}", input.serial),
                    &source,
                    &target,
                )?;
            }
        }
    }
    Ok(())
}
