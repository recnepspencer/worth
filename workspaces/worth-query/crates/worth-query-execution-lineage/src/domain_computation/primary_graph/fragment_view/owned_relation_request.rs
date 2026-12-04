use worth_foundational::facade::AspectValue;

/// The installed names of the owned relation a door reads.
#[derive(Clone, Copy)]
pub struct OwnedRelationNames<'a> {
    pub relation: &'a str,
    pub child: &'a str,
    pub owner: &'a str,
}

/// A key encoded by the asking door's binding. The read refuses a binding the
/// key column is not declared with, and a value that binding cannot encode.
pub struct OwnedChildKey {
    value_type: &'static str,
    value: Option<AspectValue>,
}

use crate::domain_computation::primary_graph::schema_layout::WorthQueryOwnedChildrenLayout;
use worth_query_declaration::facade::application_schema::{
    ApplicationOperationDecisionReadTarget, ApplicationRelationRef, ApplicationScalarValueBinding,
};

impl<'a> OwnedRelationNames<'a> {
    pub(crate) fn of<Schema, Relation, Child, Owner>(
        relation: &'a ApplicationRelationRef<Schema, Relation, Child, Owner>,
    ) -> Self {
        Self {
            relation: relation.name(),
            child: relation.from(),
            owner: relation.to(),
        }
    }

    pub(crate) fn target(self) -> ApplicationOperationDecisionReadTarget {
        ApplicationOperationDecisionReadTarget::Relation {
            relation: self.relation.to_owned(),
            from: self.child.to_owned(),
            to: self.owner.to_owned(),
        }
    }
}

impl OwnedChildKey {
    pub fn encoded<Binding: ApplicationScalarValueBinding>(key: &Binding::Value) -> Self {
        Self {
            value_type: Binding::IDENTITY_NAME,
            value: Binding::encode(key).ok(),
        }
    }

    pub(crate) fn admit(self, layout: &WorthQueryOwnedChildrenLayout) -> Option<AspectValue> {
        self.value
            .filter(|_| layout.key_value_type == self.value_type)
    }
}
