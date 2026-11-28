//! Complete affected prior components; proposed components use checked delta maintenance.
use super::*;
pub mod partition;
pub(super) use partition::maintain;

pub(super) fn groups(
    seeds: &BTreeSet<EntityId>,
    view: &InvariantStateView<'_>,
    contract: &AggregateIdentityContractDeclaration,
    endpoints: Option<&scoped::EndpointAvailability<'_, '_>>,
    work: &mut AggregateWork<'_, '_, '_, '_>,
) -> BuildResult<Vec<BTreeSet<EntityId>>> {
    let mut visited = BTreeSet::new();
    let mut groups = Vec::new();
    for &seed in seeds {
        work.checkpoint(1)?;
        if visited.contains(&seed) {
            continue;
        }
        let Some(metadata) = view.entity_metadata(seed) else {
            continue;
        };
        work.acquired_source(Acquisition::Entity)?;
        if metadata.kind_id != contract.member_kind {
            continue;
        }
        work.witness_entity(&metadata)?;
        let members = walk_native_breadth_first(
            &[seed],
            &mut CouplingRead {
                view,
                contract,
                endpoints,
                work,
            },
        )?;
        for &member in &members {
            work.retain(extent::seed())?;
            visited.insert(member);
        }
        work.retain(extent::group())?;
        groups.push(members);
    }
    Ok(groups)
}

struct CouplingRead<'a, 'state, 'work, 'scope, 'authority, 'memory> {
    view: &'a InvariantStateView<'state>,
    contract: &'a AggregateIdentityContractDeclaration,
    endpoints: Option<&'a scoped::EndpointAvailability<'a, 'state>>,
    work: &'a mut AggregateWork<'work, 'scope, 'authority, 'memory>,
}
impl BreadthFirstRead for CouplingRead<'_, '_, '_, '_, '_, '_> {
    type Error = worth_execution::MapKernelFailure<PlanDenial>;
    fn seed(&mut self, _: EntityId) -> BuildResult<()> {
        self.work.checkpoint(1)
    }
    fn retain(&mut self, _: EntityId, _: usize) -> BuildResult<()> {
        self.work.retain(extent::frontier_vertex())
    }
    fn expand(
        &mut self,
        entity: EntityId,
        _: usize,
        mut enqueue: impl FnMut(&mut Self, EntityId) -> BuildResult<()>,
    ) -> BuildResult<()> {
        for outgoing in [true, false] {
            for &kind in self
                .contract
                .source
                .stored_relations()
                .expect("stored components")
            {
                for id in source_candidates(self.view, entity, kind, outgoing, self.work)? {
                    if let Some(neighbor) = self.neighbor(id, entity, kind, outgoing)? {
                        enqueue(self, neighbor)?;
                    }
                }
            }
        }
        Ok(())
    }
}

impl CouplingRead<'_, '_, '_, '_, '_, '_> {
    fn neighbor(
        &mut self,
        id: RelationId,
        entity: EntityId,
        kind: crate::contracts::identity::data::primitives::KindId,
        outgoing: bool,
    ) -> BuildResult<Option<EntityId>> {
        self.work.checkpoint(1)?;
        let Some(edge) = self.view.relation_metadata(id) else {
            return Ok(None);
        };
        self.work.acquired_source(Acquisition::Relation)?;
        let (anchor, neighbor) = if outgoing {
            (edge.source, edge.target)
        } else {
            (edge.target, edge.source)
        };
        if edge.kind_id != kind || anchor != entity {
            return Ok(None);
        }
        let Some(metadata) = self.view.entity_metadata(neighbor) else {
            if let Some(endpoints) = self.endpoints {
                endpoints.accept_absent(neighbor, self.work)?;
            }
            return Ok(None);
        };
        self.work.acquired_source(Acquisition::Entity)?;
        if metadata.kind_id != self.contract.member_kind {
            return self.work.invalid(PlanDenial::InvalidComponentGraph);
        }
        self.work.witness_entity(&metadata)?;
        Ok(Some(neighbor))
    }
}
