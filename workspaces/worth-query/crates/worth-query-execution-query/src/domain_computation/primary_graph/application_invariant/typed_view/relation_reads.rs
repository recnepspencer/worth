use std::marker::PhantomData;
use worth_relational::facade::{
    identity::{EntityId, KindId, RelationId},
    runtime::StructuralRelationView,
};

use super::{
    denial, map_structural_error, ApplicationInvariantAdmissionAccess, InvariantReadObservation,
    WorthQueryApplicationInvariantEntity, WorthQueryApplicationInvariantReadView,
    WorthQueryApplicationInvariantRelation,
};
use crate::domain_computation::primary_graph::application_invariant::{
    WorthQueryApplicationInvariantRelationBinding, WorthQueryInvariantAccessDenial,
    WorthQueryInvariantAccessDenialKind,
};

impl<Schema> WorthQueryApplicationInvariantReadView<'_, Schema> {
    pub fn relations_from<Relation, From, To>(
        &self,
        binding: &WorthQueryApplicationInvariantRelationBinding<Schema, Relation, From, To>,
        from: &WorthQueryApplicationInvariantEntity<Schema, From>,
    ) -> Result<
        Vec<WorthQueryApplicationInvariantRelation<Schema, Relation, From, To>>,
        WorthQueryInvariantAccessDenial,
    > {
        self.relations(binding, from, true)
    }

    pub fn relations_to<Relation, From, To>(
        &self,
        binding: &WorthQueryApplicationInvariantRelationBinding<Schema, Relation, From, To>,
        to: &WorthQueryApplicationInvariantEntity<Schema, To>,
    ) -> Result<
        Vec<WorthQueryApplicationInvariantRelation<Schema, Relation, From, To>>,
        WorthQueryInvariantAccessDenial,
    > {
        self.relations(binding, to, false)
    }

    fn relations<Relation, From, To, Endpoint>(
        &self,
        binding: &WorthQueryApplicationInvariantRelationBinding<Schema, Relation, From, To>,
        endpoint: &WorthQueryApplicationInvariantEntity<Schema, Endpoint>,
        outgoing: bool,
    ) -> Result<
        Vec<WorthQueryApplicationInvariantRelation<Schema, Relation, From, To>>,
        WorthQueryInvariantAccessDenial,
    > {
        self.check_binding(&binding.binding_identity)?;
        self.relations
            .require_relation_kind(binding.relation_kind)
            .map_err(|error| map_structural_error(error, "relation kind"))?;
        self.check_entity(
            endpoint,
            if outgoing {
                binding.from_kind
            } else {
                binding.to_kind
            },
        )?;
        let kinds = RelationKinds {
            relation: binding.relation_kind,
            from: binding.from_kind,
            to: binding.to_kind,
        };
        let mut typed = Vec::new();
        read_relations(
            &self.relations,
            &self.admission,
            self.reads,
            kinds,
            endpoint.entity_id,
            outgoing,
            &mut |relation_id, from, to| {
                typed.push(WorthQueryApplicationInvariantRelation {
                    relation_id,
                    from: self.entity(from, kinds.from),
                    to: self.entity(to, kinds.to),
                    _marker: PhantomData,
                });
            },
        )?;
        Ok(typed)
    }
}

#[derive(Clone, Copy)]
struct RelationKinds {
    relation: KindId,
    from: KindId,
    to: KindId,
}

fn read_relations(
    relations: &StructuralRelationView<'_>,
    admission: &ApplicationInvariantAdmissionAccess,
    reads: &InvariantReadObservation,
    kinds: RelationKinds,
    endpoint: EntityId,
    outgoing: bool,
    receive: &mut dyn FnMut(RelationId, EntityId, EntityId),
) -> Result<(), WorthQueryInvariantAccessDenial> {
    let ids = if outgoing {
        relations.outgoing_relations_for_entity(endpoint)
    } else {
        relations.incoming_relations_for_entity(endpoint)
    }
    .map_err(|error| {
        denial(
            WorthQueryInvariantAccessDenialKind::WorkBudgetExceeded,
            format!("{error:?}"),
        )
    })?;
    reads.adjacency();
    for id in ids {
        let record = relations
            .relation(id)
            .map_err(|error| map_structural_error(error, "relation record"))?;
        reads.edge();
        if record.kind_id != kinds.relation {
            continue;
        }
        let from_kind = relations
            .entity_kind(record.source)
            .map_err(|error| map_structural_error(error, "relation source"))?;
        reads.endpoint();
        let to_kind = relations
            .entity_kind(record.target)
            .map_err(|error| map_structural_error(error, "relation target"))?;
        reads.endpoint();
        if from_kind != kinds.from || to_kind != kinds.to {
            return Err(denial(
                WorthQueryInvariantAccessDenialKind::WrongEntityKind,
                "relation endpoint kind",
            ));
        }
        admission.relation(record.relation_id, relations.read_budget())?;
        admission.entity(record.source, relations.read_budget())?;
        admission.entity(record.target, relations.read_budget())?;
        receive(record.relation_id, record.source, record.target);
    }
    Ok(())
}
