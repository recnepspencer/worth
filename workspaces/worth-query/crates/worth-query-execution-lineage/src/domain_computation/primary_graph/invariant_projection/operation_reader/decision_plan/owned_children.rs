//! Keyed and ordered child reads of an owned relation.
//!
//! A keyed read seeks one point of the owned-key index. The ordered read
//! follows the owner's incoming edges, reads every child's key field and sorts
//! by `(key, child identity)` in memory; it does not scan the index.
use std::cell::RefCell;

use super::super::super::traversal::{foreign, work_budget_exceeded};
use super::{decision_traversal_denial, relation_target};
use crate::domain_computation::primary_graph::{
    application_attempt::{
        fact::owned_child::{OwnedChildObservation, OwnedChildPoint},
        WorthQuerySourceCurrentnessFailure as ReadFailure,
    },
    schema_layout::WorthQueryOwnedChildrenLayout,
    HandlerExecutionDenial, WorthQueryInvariantEntityIdentity,
    WorthQueryInvariantProjectionTraversalDenial as Denial,
    WorthQueryInvariantProjectionTraversalDenialKind as Kind,
};
use worth_foundational::facade::AspectValue;
use worth_query_declaration::facade::application_schema::{
    fragment::{Fragment, OwnedRelation, Scalar},
    ApplicationFieldBindingLocus,
};
use worth_query_installation::facade::{
    ApplicationOperationDecisionReadTarget, ApplicationRelationRef, ApplicationScalarValueBinding,
    ApplicationSchema, OperationReads,
};

impl<Schema: ApplicationSchema, Operation, const MUTABLE: bool>
    super::WorthQueryApplicationOperationInvariantProjectionReader<
        '_,
        '_,
        Schema,
        Operation,
        MUTABLE,
    >
{
    /// Seek one child by its key under `owner`. The exact point, present or
    /// absent, is the only dependency recorded.
    #[allow(clippy::type_complexity)]
    pub fn decision_owned_child_by_key<Relation, Key>(
        &mut self,
        owner: &WorthQueryInvariantEntityIdentity<Schema, Relation::To>,
        key: &Key,
    ) -> Result<
        Option<WorthQueryInvariantEntityIdentity<Schema, Relation::Child>>,
        HandlerExecutionDenial,
    >
    where
        Relation: OwnedRelation<Schema> + OperationReads<Operation>,
        Key: 'static,
        <Relation::Fragment as Fragment>::Bindings: Scalar<Key>,
    {
        type Binding<F, Key> = <<F as Fragment>::Bindings as Scalar<Key>>::Binding;
        let relation = Relation::owned_reference();
        let layout = self
            .owned_layout(&relation)
            .map_err(HandlerExecutionDenial::new)?;
        if layout.key_value_type != Binding::<Relation::Fragment, Key>::IDENTITY_NAME {
            return Err(refuse(Kind::OwnedKeyRejected, relation.name()));
        }
        let key = Binding::<Relation::Fragment, Key>::encode(key)
            .map_err(|_| refuse(Kind::OwnedKeyRejected, relation.name()))?;
        let point = self
            .owned_point(&relation, &layout, owner, key)
            .map_err(HandlerExecutionDenial::new)?;
        let child = self.read_owned_point(point, relation.name())?;
        let Some(child) = child else {
            return Ok(None);
        };
        self.reader.realized_scope.record(child);
        let execution = self.reader.execution;
        self.reader
            .endpoint(execution, child, layout.child_kind, relation.from())
            .map(Some)
            .map_err(HandlerExecutionDenial::new)
    }

    /// Every live child of `owner` in `(key, child identity)` order. The whole
    /// membership and every key in it are dependencies.
    #[allow(clippy::type_complexity)]
    pub fn decision_owned_children<Relation>(
        &mut self,
        owner: &WorthQueryInvariantEntityIdentity<Schema, Relation::To>,
    ) -> Result<Vec<WorthQueryInvariantEntityIdentity<Schema, Relation::Child>>, Denial>
    where
        Relation: OwnedRelation<Schema> + OperationReads<Operation>,
    {
        let relation = Relation::owned_reference();
        let layout = self.owned_layout(&relation)?;
        let key = key_locus(&relation, &layout);
        self.admit_decision_target(&key_target(&key))
            .map_err(|denial| decision_traversal_denial(&denial))?;
        let edges = self.decision_relations_to(Relation::owned_reference(), owner)?;
        let mut children = Vec::with_capacity(edges.len());
        for child in edges.into_iter().map(|edge| edge.into_from()) {
            let value = self.owned_key_value(&child, &key, &layout, relation.name())?;
            children.push((value, child));
        }
        children.sort_by(|(left, a), (right, b)| {
            left.cmp(right).then_with(|| a.entity_id.cmp(&b.entity_id))
        });
        Ok(children.into_iter().map(|(_, child)| child).collect())
    }

    fn owned_layout<Relation, Child, Owner>(
        &self,
        relation: &ApplicationRelationRef<Schema, Relation, Child, Owner>,
    ) -> Result<WorthQueryOwnedChildrenLayout, Denial> {
        self.reader
            .layout
            .owned_children(relation.name())
            .cloned()
            .ok_or_else(|| Denial::new(Kind::OwnedKeyNotDeclared, relation.name()))
    }

    /// Both the edge and the key column are this operation's declared reads.
    fn owned_point<Relation, Child, Owner>(
        &self,
        relation: &ApplicationRelationRef<Schema, Relation, Child, Owner>,
        layout: &WorthQueryOwnedChildrenLayout,
        owner: &WorthQueryInvariantEntityIdentity<Schema, Owner>,
        key: AspectValue,
    ) -> Result<OwnedChildPoint, Denial> {
        let locus = key_locus(relation, layout);
        for target in [relation_target(relation), key_target(&locus)] {
            self.admit_decision_target(&target)
                .map_err(|denial| decision_traversal_denial(&denial))?;
        }
        let phase = self
            .reader
            .native
            .candidate_identity()
            .map(|identity| identity.qualification());
        if owner.kind != layout.owner_kind
            || !owner.native_identity().local_to(
                self.reader.authority_identity,
                phase,
                relation.to(),
            )
        {
            return Err(foreign(relation.name()));
        }
        let key_index = self
            .reader
            .layout
            .equality_field(locus.entity(), locus.aspect(), locus.field())
            .and_then(|field| field.equality_index_id)
            .ok_or_else(|| Denial::new(Kind::OwnedKeyIndexUnavailable, relation.name()))?;
        Ok(OwnedChildPoint {
            index: layout.index_id,
            key_index,
            relation_kind: layout.relation_kind,
            child_kind: layout.child_kind,
            locator: layout.key_locator.clone(),
            owner: owner.entity_id,
            key,
        })
    }

    fn read_owned_point(
        &mut self,
        point: OwnedChildPoint,
        subject: &str,
    ) -> Result<Option<worth_relational::facade::identity::EntityId>, HandlerExecutionDenial> {
        if !self.reader.work_budget.consume(1) {
            return Err(HandlerExecutionDenial::new(work_budget_exceeded(subject)));
        }
        let execution = self.reader.execution;
        let answer = match self.reader.native.applied_pin() {
            Some(candidate) => point.read_pinned(candidate, execution),
            None => match self.reader.native.committed_runtime() {
                Some(runtime) => point.read_committed(runtime, execution, self.reader.snapshot),
                None => Err(ReadFailure::Unavailable),
            },
        };
        let answer = match answer {
            Ok(answer) => answer,
            Err(ReadFailure::Execution(cause)) => {
                self.reader.native_read_stop.get_or_insert(cause);
                return Err(refuse(
                    Kind::ReadExecution(crate::facade::primary_graph::relational_execution_kind(
                        cause, None,
                    )),
                    subject,
                ));
            }
            Err(_) => return Err(refuse(Kind::OwnedKeyIndexUnavailable, subject)),
        };
        if !self.reader.work_budget.consume(answer.examined()) {
            return Err(HandlerExecutionDenial::new(work_budget_exceeded(subject)));
        }
        self.reader.work.record_lookup(answer.examined());
        self.reader
            .dependent_source_facts
            .capture(
                OwnedChildObservation::fact(point, answer.child()),
                self.reader.retention_control,
            )
            .map_err(HandlerExecutionDenial::new)?;
        Ok(answer.child())
    }

    fn owned_key_value<Child>(
        &mut self,
        child: &WorthQueryInvariantEntityIdentity<Schema, Child>,
        key: &ApplicationFieldBindingLocus,
        layout: &WorthQueryOwnedChildrenLayout,
        subject: &str,
    ) -> Result<AspectValue, Denial> {
        self.native_decision()
            .tracked_field(child.native_identity(), key)
            .map_err(|denial| decision_traversal_denial(&denial))?;
        if !self.reader.work_budget.consume(1) {
            return Err(work_budget_exceeded(subject));
        }
        let value = RefCell::new(None);
        self.reader
            .native
            .observe_field(
                self.reader.execution,
                self.reader.snapshot,
                child.entity_id,
                layout.child_kind,
                &layout.key_locator,
                |observed| *value.borrow_mut() = observed.value().cloned(),
            )
            .map_err(|cause| {
                self.reader.native_read_stop.get_or_insert(cause);
                Denial::new(
                    Kind::ReadExecution(crate::facade::primary_graph::relational_execution_kind(
                        cause, None,
                    )),
                    subject,
                )
            })?;
        self.reader.work.record_fields(1);
        value
            .into_inner()
            .ok_or_else(|| Denial::new(Kind::EndpointUnavailable, subject))
    }
}

fn refuse(kind: Kind, subject: &str) -> HandlerExecutionDenial {
    HandlerExecutionDenial::new(Denial::new(kind, subject))
}

fn key_target(locus: &ApplicationFieldBindingLocus) -> ApplicationOperationDecisionReadTarget {
    ApplicationOperationDecisionReadTarget::Field {
        entity: locus.entity().to_owned(),
        aspect: locus.aspect().to_owned(),
        field: locus.field().to_owned(),
    }
}

fn key_locus<Schema, Relation, Child, Owner>(
    relation: &ApplicationRelationRef<Schema, Relation, Child, Owner>,
    layout: &WorthQueryOwnedChildrenLayout,
) -> ApplicationFieldBindingLocus {
    ApplicationFieldBindingLocus::new(
        relation.from(),
        layout.key_aspect.as_str(),
        layout.key_field.as_str(),
    )
}
