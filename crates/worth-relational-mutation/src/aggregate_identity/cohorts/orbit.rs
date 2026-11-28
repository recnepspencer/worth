//! Walk the installed stored permutation under the original aggregate payer.
use super::*;

pub(super) struct OrbitRead<'a, 'state, 'work, 'scope, 'authority, 'memory> {
    pub(super) view: &'a InvariantStateView<'state>,
    pub(super) contract: &'a AggregateIdentityContractDeclaration,
    pub(super) additions: &'a BTreeMap<EntityId, BTreeSet<RelationId>>,
    pub(super) endpoints: Option<&'a scoped::EndpointAvailability<'a, 'state>>,
    pub(super) work: &'a mut AggregateWork<'work, 'scope, 'authority, 'memory>,
}
impl BreadthFirstRead for OrbitRead<'_, '_, '_, '_, '_, '_> {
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
        self.work.checkpoint(1)?;
        let metadata = self.view.entity_metadata(entity);
        if metadata.is_some() {
            self.work.acquired(Acquisition::Entity)?;
        }
        if metadata.is_none_or(|entry| entry.kind_id != self.contract.member_kind) {
            return self.work.invalid(PlanDenial::InvalidPermutation);
        }
        let ids = outgoing(self.view, entity, self.work)?;
        let mut edges = BTreeSet::new();
        for id in ids
            .into_iter()
            .chain(self.additions.get(&entity).into_iter().flatten().copied())
        {
            self.work.checkpoint(1)?;
            let Some(edge) = self.view.relation_metadata(id) else {
                continue;
            };
            self.work.acquired(Acquisition::Relation)?;
            if Some(edge.kind_id) == self.contract.source.orbit_relation() && edge.source == entity
            {
                if let Some(endpoints) = self.endpoints {
                    self.work.checkpoint(1)?;
                    if self.view.entity_metadata(edge.target).is_none() {
                        endpoints.accept_absent(edge.target, self.work)?;
                    } else {
                        self.work.acquired(Acquisition::Entity)?;
                    }
                }
                self.work.retain(extent::successor_edge())?;
                edges.insert((id, edge.target));
            }
        }
        if edges.len() != 1 {
            return self.work.invalid(PlanDenial::InvalidPermutation);
        }
        enqueue(self, edges.first().expect("exactly one successor").1)
    }
}
