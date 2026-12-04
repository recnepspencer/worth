//! A sealed relation fact must have endpoints in its coupled read image.
use super::WorthQueryApplicationObservedFact as Fact;
use worth_execution::ExecutionRequest;
use worth_query_execution_contracts::facade::WorthQueryApplicationAttemptDenialKind as Kind;
use worth_query_execution_contracts::facade::WorthQueryApplicationAttemptDenial as Denial;
use worth_relational::facade::runtime::{
    RelationalAppliedCandidateReadIdentity, RelationalPinnedRead,
};

pub(super) fn require(
    execution: &ExecutionRequest<'_, '_>,
    pin: &RelationalPinnedRead<RelationalAppliedCandidateReadIdentity>,
    fact: Fact,
) -> Result<Fact, Denial> {
    if pin.coupled_chain_overlay().is_none() {
        return Ok(fact);
    }
    let view = pin.project_candidate();
    let endpoint = |entity| match view.coupled_relation_endpoint_coherent(execution, entity) {
        Ok(true) => Ok(()),
        Ok(false) => Err(Denial::new(
            Kind::MissingAuthoritativeFact,
            "coupled relation endpoint",
        )),
        Err(cause) => Err(Denial::relational_read_stopped(
            cause,
            "coupled relation endpoint",
        )),
    };
    match &fact {
        Fact::RelationFieldRevision(observed) => {
            endpoint(observed.edge.from)?;
            endpoint(observed.edge.to)?;
        }
        Fact::Relation {
            from,
            to,
            matching_relations,
            ..
        } if !matching_relations.is_empty() => {
            endpoint(*from)?;
            endpoint(*to)?;
        }
        Fact::Adjacency { relations, .. } => {
            for relation in relations {
                endpoint(relation.from)?;
                endpoint(relation.to)?;
            }
        }
        _ => {}
    }
    Ok(fact)
}
