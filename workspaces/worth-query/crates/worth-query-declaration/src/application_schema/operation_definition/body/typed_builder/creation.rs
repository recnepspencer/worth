//! Typed initialization and links for the body builder's declared creation.
use super::*;
use crate::application_schema::operation_definition::body::ApplicationOperationBodyCreationBuilder;
use crate::application_schema::{ApplicationRelationRef, OperationLinks, OperationUnlinks};

/// Chained creation builder entered from [`TypedApplicationOperationBodyBuilder::create_in_scope`].
pub struct TypedApplicationOperationBodyCreationBuilder<Schema, Operation, Input, Entity> {
    pub(super) operation: ApplicationOperationRef<Schema, Operation, Input>,
    pub(super) state:
        Result<ApplicationOperationBodyCreationBuilder<Schema, Operation, Input, Entity>, Denial>,
}

impl<Schema, Operation, Input, Entity>
    TypedApplicationOperationBodyCreationBuilder<Schema, Operation, Input, Entity>
{
    pub(in crate::application_schema::operation_definition::body) fn step(
        self,
        apply: impl FnOnce(
            ApplicationOperationBodyCreationBuilder<Schema, Operation, Input, Entity>,
        ) -> Result<
            ApplicationOperationBodyCreationBuilder<Schema, Operation, Input, Entity>,
            Denial,
        >,
    ) -> Self {
        Self {
            operation: self.operation,
            state: self.state.and_then(apply),
        }
    }

    pub fn initialize<Selection: RecordSelection<Entity = Entity>>(
        self,
        field: Selection,
        value: Selection::Value,
    ) -> Self {
        self.step(|builder| builder.initialize(field, value))
    }

    pub fn initialize_input<Selection: RecordSelection<Entity = Entity>>(
        self,
        field: Selection,
        input: InputMember<Operation::InputBinding, Selection::Value>,
    ) -> Self
    where
        Operation: ApplicationOperationMarkerIdentity<Schema>,
        Operation::InputBinding: ApplicationStructuredValueBinding<Value = Input>,
    {
        self.step(|builder| builder.initialize_typed_input(field, input))
    }

    pub fn initialize_optional_input<Selection: RecordSelection<Entity = Entity>>(
        self,
        field: Selection,
        input: InputMember<Operation::InputBinding, Selection::Value, true>,
    ) -> Self
    where
        Operation: ApplicationOperationMarkerIdentity<Schema>,
        Operation::InputBinding: ApplicationStructuredValueBinding<Value = Input>,
    {
        self.step(|builder| builder.initialize_typed_optional_input(field, input))
    }

    pub fn initialize_from_scope<Source, Field>(self, source: Source, field: Field) -> Self
    where
        Source: RecordSelection,
        Field: RecordSelection<Entity = Entity, Value = Source::Value, Binding = Source::Binding>,
    {
        self.step(|builder| builder.initialize_from_scope(source, field))
    }

    pub fn link_from_scope<Relation: OperationLinks<Operation>, Scope>(
        self,
        relation: ApplicationRelationRef<Schema, Relation, Scope, Entity>,
        key: &str,
    ) -> Self {
        self.step(|builder| builder.link_from_scope(relation, key))
    }

    pub fn link_to_scope<Relation: OperationLinks<Operation>, Scope>(
        self,
        relation: ApplicationRelationRef<Schema, Relation, Entity, Scope>,
        key: &str,
    ) -> Self {
        self.step(|builder| builder.link_to_scope(relation, key))
    }

    /// Links the created entity to itself; `self_edges = false` relations are refused.
    pub fn link_to_self<Relation: OperationLinks<Operation>>(
        self,
        relation: ApplicationRelationRef<Schema, Relation, Entity, Entity>,
        key: &str,
    ) -> Self {
        self.step(|builder| builder.link_to_self(relation, key))
    }

    pub fn replace_from_scope<Relation, Scope>(
        self,
        relation: ApplicationRelationRef<Schema, Relation, Scope, Entity>,
        key: &str,
    ) -> Self
    where
        Relation:
            OperationReads<Operation> + OperationLinks<Operation> + OperationUnlinks<Operation>,
    {
        self.step(|builder| builder.replace_from_scope(relation, key))
    }

    /// Returns the underlying low-level creation builder when specialized steps are needed.
    pub fn into_inner(
        self,
    ) -> Result<ApplicationOperationBodyCreationBuilder<Schema, Operation, Input, Entity>, Denial>
    {
        self.state
    }

    pub fn finish(self) -> Result<ApplicationOperationBody<Schema, Operation, Input>, Denial> {
        self.state?.finish()
    }

    /// Finishes the creation body and attaches it to a pure operation definition.
    pub fn finish_pure_definition(
        self,
    ) -> Result<ApplicationOperationDefinition<Schema, Operation, Input>, Denial> {
        let operation = self.operation;
        let body = self.state?.finish()?;
        operation.pure_body_definition(body)
    }
}
