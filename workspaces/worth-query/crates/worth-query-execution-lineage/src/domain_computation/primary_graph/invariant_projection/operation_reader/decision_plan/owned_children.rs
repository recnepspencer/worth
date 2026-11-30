//! Keyed and ordered child reads of an owned relation.
//!
//! A keyed read seeks one point of the owned-key index. The ordered read
//! follows the owner's incoming edges, reads every child's key field and sorts
//! by `(key, child identity)` in memory; it does not scan the index.
//!
//! The decision reader's typed doors and a fragment view's read port name their
//! relation and key, and both run the same read.
use std::cell::RefCell;

use super::super::super::{
    native_read::NativeIdentity,
    traversal::{foreign, work_budget_exceeded},
};
use super::decision_traversal_denial;
use crate::domain_computation::primary_graph::{
    application_attempt::{
        fact::owned_child::{OwnedChildObservation, OwnedChildPoint},
        WorthQueryApplicationAdjacencyDirection, WorthQuerySourceCurrentnessFailure as ReadFailure,
    },
    schema_layout::WorthQueryOwnedChildrenLayout,
    HandlerExecutionDenial, WorthQueryInvariantEntityIdentity,
    WorthQueryInvariantProjectionTraversalDenial as Denial,
    WorthQueryInvariantProjectionTraversalDenialKind as Kind,
};
use worth_foundational::facade::AspectValue;
use worth_query_declaration::facade::application_schema::{
    fragment::{Fragment, OwnedRelation, Scalar},
    ApplicationFieldBindingLocus, RelationDirection,
};
use worth_query_installation::facade::{
    ApplicationOperationDecisionReadTarget, ApplicationRelationRef, ApplicationScalarValueBinding,
    ApplicationSchema, OperationReads,
};

/// The installed names of the owned relation a door reads.
#[derive(Clone, Copy)]
pub struct OwnedRelationNames<'a> {
    pub relation: &'a str,
    pub child: &'a str,
    pub owner: &'a str,
}

impl<'a> OwnedRelationNames<'a> {
    fn of<Schema, Relation, Child, Owner>(
        relation: &'a ApplicationRelationRef<Schema, Relation, Child, Owner>,
    ) -> Self {
        Self {
            relation: relation.name(),
            child: relation.from(),
            owner: relation.to(),
        }
    }

    fn target(self) -> ApplicationOperationDecisionReadTarget {
        ApplicationOperationDecisionReadTarget::Relation {
            relation: self.relation.to_owned(),
            from: self.child.to_owned(),
            to: self.owner.to_owned(),
        }
    }
}

/// A key encoded by the asking door's binding. The read refuses a binding the
/// key column is not declared with, and a value that binding cannot encode.
pub struct OwnedChildKey {
    value_type: &'static str,
    value: Option<AspectValue>,
}

impl OwnedChildKey {
    pub fn encoded<Binding: ApplicationScalarValueBinding>(key: &Binding::Value) -> Self {
        Self {
            value_type: Binding::IDENTITY_NAME,
            value: Binding::encode(key).ok(),
        }
    }

    fn admit(self, layout: &WorthQueryOwnedChildrenLayout) -> Option<AspectValue> {
        self.value
            .filter(|_| layout.key_value_type == self.value_type)
    }
}

impl<Schema: ApplicationSchema, Operation, const MUTABLE: bool>
    super::WorthQueryApplicationOperationInvariantProjectionReader<
        '_,
        '_,
        Schema,
        Operation,
        MUTABLE,
    >
{
    /// [`Self::owned_child_by_key`] for a relation its schema's reference names.
    #[allow(clippy::type_complexity)]
    pub fn decision_owned_child_by_key<Relation, Key>(
        &mut self,
        owner: &WorthQueryInvariantEntityIdentity<Schema, Relation::To>,
        key: &Key,
    ) -> Result<
        Option<WorthQueryInvariantEntityIdentity<Schema, Relation::From>>,
        HandlerExecutionDenial,
    >
    where
        Relation: OwnedRelation<Schema> + OperationReads<Operation>,
        Key: 'static,
        <Relation::Fragment as Fragment>::Bindings: Scalar<Key>,
    {
        type Binding<F, Key> = <<F as Fragment>::Bindings as Scalar<Key>>::Binding;
        let child = self.owned_child_by_key(
            OwnedRelationNames::of(&Relation::owned_reference()),
            owner.native_identity(),
            OwnedChildKey::encoded::<Binding<Relation::Fragment, Key>>(key),
        )?;
        Ok(child.map(WorthQueryInvariantEntityIdentity::into_typed))
    }

    /// [`Self::owned_children`] for a relation its schema's reference names.
    pub fn decision_owned_children<Relation>(
        &mut self,
        owner: &WorthQueryInvariantEntityIdentity<Schema, Relation::To>,
    ) -> Result<Vec<WorthQueryInvariantEntityIdentity<Schema, Relation::From>>, Denial>
    where
        Relation: OwnedRelation<Schema> + OperationReads<Operation>,
    {
        let children = self.owned_children(
            OwnedRelationNames::of(&Relation::owned_reference()),
            owner.native_identity(),
        )?;
        Ok(children
            .into_iter()
            .map(WorthQueryInvariantEntityIdentity::into_typed)
            .collect())
    }

    /// Seek one child by its key under `owner`. The exact point, present or
    /// absent, is the only dependency recorded.
    pub(crate) fn owned_child_by_key(
        &mut self,
        relation: OwnedRelationNames<'_>,
        owner: NativeIdentity<'_>,
        key: OwnedChildKey,
    ) -> Result<Option<WorthQueryInvariantEntityIdentity<(), ()>>, HandlerExecutionDenial> {
        let layout = self
            .owned_layout(relation)
            .map_err(HandlerExecutionDenial::new)?;
        let key = key
            .admit(&layout)
            .ok_or_else(|| refuse(Kind::OwnedKeyRejected, relation.relation))?;
        let point = self
            .owned_point(relation, &layout, owner, key)
            .map_err(HandlerExecutionDenial::new)?;
        let child = self.read_owned_point(point, relation.relation)?;
        let Some(child) = child else {
            return Ok(None);
        };
        self.reader.realized_scope.record(child);
        let execution = self.reader.execution;
        self.reader
            .native_read()
            .endpoint(execution, child, layout.child_kind, relation.child)
            .map(Some)
            .map_err(HandlerExecutionDenial::new)
    }

    /// Every live child of `owner` in `(key, child identity)` order. The whole
    /// membership and every key in it are dependencies.
    pub(crate) fn owned_children(
        &mut self,
        relation: OwnedRelationNames<'_>,
        owner: NativeIdentity<'_>,
    ) -> Result<Vec<WorthQueryInvariantEntityIdentity<(), ()>>, Denial> {
        let layout = self.owned_layout(relation)?;
        let key = key_locus(relation, &layout);
        self.admit_owned_reads(relation, &key)?;
        let members = self.recorded_adjacency(
            &relation.target(),
            owner.entity_id,
            WorthQueryApplicationAdjacencyDirection::Incoming,
            |reader| {
                let mut members = Vec::new();
                reader.native_read().relations(
                    relation.relation,
                    relation.child,
                    relation.owner,
                    owner,
                    RelationDirection::Reverse,
                    &mut |_, child, _| members.push(child),
                )?;
                Ok::<_, Denial>(members)
            },
        )?;
        let mut children = Vec::with_capacity(members.len());
        for child in members {
            let value = self.owned_key_value(&child, &key, &layout, relation.relation)?;
            children.push((value, child));
        }
        children.sort_by(|(left, a), (right, b)| {
            left.cmp(right).then_with(|| a.entity_id.cmp(&b.entity_id))
        });
        Ok(children.into_iter().map(|(_, child)| child).collect())
    }

    fn owned_layout(
        &self,
        relation: OwnedRelationNames<'_>,
    ) -> Result<WorthQueryOwnedChildrenLayout, Denial> {
        self.reader
            .layout
            .owned_children(relation.relation)
            .cloned()
            .ok_or_else(|| Denial::new(Kind::OwnedKeyNotDeclared, relation.relation))
    }

    /// Both the edge and the key column are this operation's declared reads.
    fn admit_owned_reads(
        &self,
        relation: OwnedRelationNames<'_>,
        key: &ApplicationFieldBindingLocus,
    ) -> Result<(), Denial> {
        for target in [relation.target(), key_target(key)] {
            self.admit_decision_target(&target)
                .map_err(|denial| decision_traversal_denial(&denial))?;
        }
        Ok(())
    }

    fn owned_point(
        &self,
        relation: OwnedRelationNames<'_>,
        layout: &WorthQueryOwnedChildrenLayout,
        owner: NativeIdentity<'_>,
        key: AspectValue,
    ) -> Result<OwnedChildPoint, Denial> {
        let locus = key_locus(relation, layout);
        self.admit_owned_reads(relation, &locus)?;
        let phase = self
            .reader
            .native
            .candidate_identity()
            .map(|identity| identity.qualification());
        if owner.kind != layout.owner_kind
            || !owner.local_to(self.reader.authority_identity, phase, relation.owner)
        {
            return Err(foreign(relation.relation));
        }
        let key_index = self
            .reader
            .layout
            .equality_field(locus.entity(), locus.aspect(), locus.field())
            .and_then(|field| field.equality_index_id)
            .ok_or_else(|| Denial::new(Kind::OwnedKeyIndexUnavailable, relation.relation))?;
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

    fn owned_key_value(
        &mut self,
        child: &WorthQueryInvariantEntityIdentity<(), ()>,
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

fn key_locus(
    relation: OwnedRelationNames<'_>,
    layout: &WorthQueryOwnedChildrenLayout,
) -> ApplicationFieldBindingLocus {
    ApplicationFieldBindingLocus::new(
        relation.child,
        layout.key_aspect.as_str(),
        layout.key_field.as_str(),
    )
}
