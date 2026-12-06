use super::capabilities::OperationReads;
use super::references::{ApplicationEntityRef, ApplicationOperationRef, ApplicationRelationRef};
use super::{
    ApplicationOperationDecisionReadTarget, ApplicationSchemaDeclarationBuilder,
    ApplicationSchemaMember,
};

mod identity;
mod reference;
mod resolution;
pub(crate) use resolution::operation_declares_decision_read;
mod scope;
#[cfg(test)]
mod shared_owner_tests;
#[cfg(test)]
mod tests;
pub use reference::ApplicationDecisionReadScopeRef;
pub use resolution::{
    application_decision_read_scope_physical_targets, application_operation_decision_read_targets,
    application_operation_derived_read_relations,
};
pub use scope::{ApplicationDecisionReadScopeDefinition, ApplicationDecisionReadScopeMeaning};

impl<Schema> ApplicationSchemaDeclarationBuilder<Schema> {
    /// Declares the exact managed Parent binding available to this operation's decision.
    /// Installation requires its scope mapping to match the mutation binding.
    pub fn operation_managed_index_read<Binding, Operation, Input>(
        self,
        operation: ApplicationOperationRef<Schema, Operation, Input>,
    ) -> Self
    where
        Schema: super::ApplicationSchema,
        Binding: crate::application_query::ApplicationQueryBinding<Schema>,
    {
        self.decision_read(
            operation.name(),
            ApplicationOperationDecisionReadTarget::ManagedIndex {
                parent: crate::application_query::ApplicationQueryBindingReference::of::<
                    Schema,
                    Binding,
                >(),
            },
        )
    }

    /// Declares the managed Parent readable at a peer scope: any `Member` that
    /// shares an `Owner` with the operation's own scope through `relation`.
    /// A read at any other scope, or for another principal, stays refused as
    /// `ForeignAssociation` before any provider call. Finalization emits one
    /// canonical decision read on the governing relation when not already
    /// declared: reaching the peer reads it, so its edits invalidate the
    /// decision, while multiple Parents on the same governing relation share
    /// that read without `DuplicateMember`.
    pub fn operation_shared_owner_managed_index_read<
        Binding,
        Operation,
        Input,
        Relation,
        Owner,
        Member,
    >(
        self,
        operation: ApplicationOperationRef<Schema, Operation, Input>,
        relation: ApplicationRelationRef<Schema, Relation, Owner, Member>,
    ) -> Self
    where
        Schema: super::ApplicationSchema,
        Binding: crate::application_query::ApplicationQueryBinding<Schema>,
        Relation: OperationReads<Operation>,
    {
        self.decision_read(
            operation.name(),
            ApplicationOperationDecisionReadTarget::SharedOwnerManagedIndex {
                parent: crate::application_query::ApplicationQueryBindingReference::of::<
                    Schema,
                    Binding,
                >(),
                relation: relation.name().to_string(),
                owner: relation.from().to_string(),
                member: relation.to().to_string(),
            },
        )
    }

    /// Optionally limits decision-read work. Omit this declaration for no operation work ceiling.
    /// Scope, authorization, source facts, cancellation and allocation admission still apply.
    pub fn operation_projection_work_budget<Operation, Input>(
        self,
        operation: ApplicationOperationRef<Schema, Operation, Input>,
        maximum_work_units: usize,
    ) -> Self {
        self.push_member(ApplicationSchemaMember::OperationProjectionWorkBudget {
            operation: operation.name().to_string(),
            maximum_work_units,
        })
    }

    pub fn operation_read_entity<Operation, Input, Entity>(
        self,
        operation: ApplicationOperationRef<Schema, Operation, Input>,
        entity: ApplicationEntityRef<Schema, Entity>,
    ) -> Self
    where
        Entity: OperationReads<Operation>,
    {
        self.decision_read(
            operation.name(),
            ApplicationOperationDecisionReadTarget::Entity {
                entity: entity.name().to_string(),
            },
        )
    }

    #[inline(always)]
    pub fn operation_read_field<Operation, Input, Field: super::fragment::RecordSelection>(
        mut self,
        operation: ApplicationOperationRef<Schema, Operation, Input>,
        field: Field,
    ) -> Self {
        let target = declared_column(
            &mut self.member_provenance.fragments,
            field.expected_recipe(),
        );
        self.decision_read(operation.name(), target)
    }

    pub fn operation_read_relation<Operation, Input, Relation, From, To>(
        self,
        operation: ApplicationOperationRef<Schema, Operation, Input>,
        relation: ApplicationRelationRef<Schema, Relation, From, To>,
    ) -> Self
    where
        Relation: OperationReads<Operation>,
    {
        self.decision_read(
            operation.name(),
            ApplicationOperationDecisionReadTarget::Relation {
                relation: relation.name().to_string(),
                from: relation.from().to_string(),
                to: relation.to().to_string(),
            },
        )
    }

    /// Declares the exact payload column this operation can inspect.
    pub fn operation_read_relation_field<
        Operation,
        Input,
        Field: super::fragment::RelationSelection,
    >(
        mut self,
        operation: ApplicationOperationRef<Schema, Operation, Input>,
        field: Field,
    ) -> Self {
        self.member_provenance
            .fragments
            .expect_field(field.expected_recipe());
        self.decision_read(
            operation.name(),
            ApplicationOperationDecisionReadTarget::RelationField {
                relation: field.entity().to_owned(),
                from: field.from().to_owned(),
                to: field.to().to_owned(),
                aspect: field.aspect().to_owned(),
                field: field.field().to_owned(),
            },
        )
    }

    fn decision_read(
        self,
        operation: &str,
        target: ApplicationOperationDecisionReadTarget,
    ) -> Self {
        self.push_member(ApplicationSchemaMember::OperationDecisionRead {
            operation: operation.to_string(),
            target,
        })
    }
}

fn declared_column(
    fragments: &mut super::fragment::provenance::FragmentProvenance,
    recipe: super::ApplicationFieldBindingRecipe,
) -> ApplicationOperationDecisionReadTarget {
    let locus = recipe.locus();
    let target = ApplicationOperationDecisionReadTarget::Field {
        entity: locus.entity().to_owned(),
        aspect: locus.aspect().to_owned(),
        field: locus.field().to_owned(),
    };
    fragments.expect_field(recipe);
    target
}
