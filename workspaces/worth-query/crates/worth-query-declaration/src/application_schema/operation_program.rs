use super::capabilities::{
    OperationCreates, OperationDeletes, OperationEmits, OperationLinks, OperationUnlinks,
};
use super::fragment::{truth::WriteInTruth, Branched, Fragment, RecordSelection};
use super::references::{
    ApplicationEffectRef, ApplicationEntityRef, ApplicationOperationRef, ApplicationRelationRef,
};
use super::{
    ApplicationOperationProgramTarget, ApplicationSchemaDeclarationBuilder, ApplicationSchemaMember,
};
mod aspect_removal;
mod record_columns;
mod relation_initialization;

impl<Schema> ApplicationSchemaDeclarationBuilder<Schema> {
    pub fn operation_create<Operation, Input, Entity>(
        self,
        operation: ApplicationOperationRef<Schema, Operation, Input>,
        entity: ApplicationEntityRef<Schema, Entity>,
    ) -> Self
    where
        Entity: OperationCreates<Operation>,
    {
        self.push_member(create_program(operation.name(), entity.name()))
    }

    pub fn operation_delete<Operation, Input, Entity>(
        self,
        operation: ApplicationOperationRef<Schema, Operation, Input>,
        entity: ApplicationEntityRef<Schema, Entity>,
    ) -> Self
    where
        Entity: OperationDeletes<Operation>,
    {
        self.push_member(delete_program(operation.name(), entity.name()))
    }

    #[inline(always)]
    pub fn operation_write<Operation, Input, Field: RecordSelection>(
        self,
        operation: ApplicationOperationRef<Schema, Operation, Input>,
        field: Field,
    ) -> Self
    where
        <Field::Fragment as Fragment>::Truth: WriteInTruth<Branched>,
    {
        self.write_column(operation, field)
    }

    #[doc(hidden)]
    #[inline(always)]
    pub fn operation_write_in_scope<Operation, Input, Scope, Field>(
        self,
        operation: ApplicationOperationRef<Schema, Operation, Input>,
        _: Scope,
        field: Field,
    ) -> Self
    where
        Scope: RecordSelection,
        Field: RecordSelection,
        <Field::Fragment as Fragment>::Truth: WriteInTruth<<Scope::Fragment as Fragment>::Truth>,
    {
        self.write_column(operation, field)
    }

    #[inline(always)]
    fn write_column<Operation, Input, Field: RecordSelection>(
        mut self,
        operation: ApplicationOperationRef<Schema, Operation, Input>,
        field: Field,
    ) -> Self {
        let target = declared_column(
            &mut self.member_provenance.fragments,
            field.expected_recipe(),
            false,
        );
        self.program(operation.name(), target)
    }

    pub fn operation_link<Operation, Input, Relation, From, To>(
        self,
        operation: ApplicationOperationRef<Schema, Operation, Input>,
        relation: ApplicationRelationRef<Schema, Relation, From, To>,
    ) -> Self
    where
        Relation: OperationLinks<Operation>,
    {
        self.push_member(link_program(
            operation.name(),
            relation.name(),
            relation.from(),
            relation.to(),
        ))
    }

    pub fn operation_unlink<Operation, Input, Relation, From, To>(
        self,
        operation: ApplicationOperationRef<Schema, Operation, Input>,
        relation: ApplicationRelationRef<Schema, Relation, From, To>,
    ) -> Self
    where
        Relation: OperationUnlinks<Operation>,
    {
        self.push_member(unlink_program(
            operation.name(),
            relation.name(),
            relation.from(),
            relation.to(),
        ))
    }

    pub fn operation_emit<Operation, Input, Effect, Payload>(
        self,
        operation: ApplicationOperationRef<Schema, Operation, Input>,
        effect: ApplicationEffectRef<Schema, Effect, Payload>,
    ) -> Self
    where
        Effect: OperationEmits<Operation>,
    {
        self.push_member(emit_program(operation.name(), effect.name()))
    }

    fn program(self, operation: &str, target: ApplicationOperationProgramTarget) -> Self {
        self.push_member(operation_program(operation, target))
    }
}

fn declared_column(
    fragments: &mut super::fragment::provenance::FragmentProvenance,
    recipe: super::ApplicationFieldBindingRecipe,
    initialize_only: bool,
) -> ApplicationOperationProgramTarget {
    let locus = recipe.locus();
    let (entity, aspect, field) = (
        locus.entity().to_owned(),
        locus.aspect().to_owned(),
        locus.field().to_owned(),
    );
    let target = if initialize_only {
        ApplicationOperationProgramTarget::InitializeField {
            entity,
            aspect,
            field,
        }
    } else {
        ApplicationOperationProgramTarget::Write {
            entity,
            aspect,
            field,
        }
    };
    fragments.expect_field(recipe);
    target
}

fn create_program(operation: &str, entity: &str) -> ApplicationSchemaMember {
    operation_program(
        operation,
        ApplicationOperationProgramTarget::Create {
            entity: entity.to_owned(),
        },
    )
}

fn delete_program(operation: &str, entity: &str) -> ApplicationSchemaMember {
    operation_program(
        operation,
        ApplicationOperationProgramTarget::Delete {
            entity: entity.to_owned(),
        },
    )
}

fn emit_program(operation: &str, effect: &str) -> ApplicationSchemaMember {
    operation_program(
        operation,
        ApplicationOperationProgramTarget::Emit {
            effect: effect.to_owned(),
        },
    )
}

fn link_program(operation: &str, relation: &str, from: &str, to: &str) -> ApplicationSchemaMember {
    operation_program(
        operation,
        ApplicationOperationProgramTarget::Link {
            relation: relation.to_owned(),
            from: from.to_owned(),
            to: to.to_owned(),
        },
    )
}

fn unlink_program(
    operation: &str,
    relation: &str,
    from: &str,
    to: &str,
) -> ApplicationSchemaMember {
    operation_program(
        operation,
        ApplicationOperationProgramTarget::Unlink {
            relation: relation.to_owned(),
            from: from.to_owned(),
            to: to.to_owned(),
        },
    )
}

fn operation_program(
    operation: &str,
    target: ApplicationOperationProgramTarget,
) -> ApplicationSchemaMember {
    ApplicationSchemaMember::OperationProgram {
        operation: operation.to_owned(),
        target,
    }
}
