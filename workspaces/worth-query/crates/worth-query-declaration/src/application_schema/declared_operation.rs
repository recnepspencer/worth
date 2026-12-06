//! Schema projection of the access facts declared once on an operation.
use super::{
    ApplicationOperationDefinition, ApplicationOperationMarkerIdentity,
    ApplicationSchemaDeclarationBuilder, ApplicationStructuredValueBinding,
};

/// Typed access supplied by `worth_query_operation!`'s `access` clause.
/// This is descriptive meaning; native installation and admission still enforce authority.
///
/// ```
/// use worth_query_declaration::facade::application_schema::*;
/// use worth_query_declaration::{worth_query_operation,
///     worth_query_structured_value_binding};
/// struct Schema;
/// struct Record;
/// impl worth_query_declaration::facade::application_schema::fragment::Entity for Record { type Placement = worth_query_declaration::facade::application_schema::fragment::Inherited;const NAME:&'static str="Record";type Aspects=();type Relations=();}
/// worth_query_structured_value_binding!(Input for () { identity: "example.operation.input.v1" });
/// worth_query_operation!(Read for Schema, input Input; access { read_entities: [Record]; });
/// fn accepts_read<T: OperationReads<Read>>() {}
/// accepts_read::<Record>();
/// ```
///
/// An undeclared member gains no capability from another member's access:
///
/// ```compile_fail,E0277
/// use worth_query_declaration::facade::application_schema::*;
/// use worth_query_declaration::{worth_query_operation,
///     worth_query_structured_value_binding};
/// struct Schema;
/// struct Record;
/// impl worth_query_declaration::facade::application_schema::fragment::Entity for Record { type Placement = worth_query_declaration::facade::application_schema::fragment::Inherited;const NAME:&'static str="Record";type Aspects=();type Relations=();}
/// struct Unlisted;
/// impl worth_query_declaration::facade::application_schema::fragment::Entity for Unlisted { type Placement = worth_query_declaration::facade::application_schema::fragment::Inherited;const NAME:&'static str="Unlisted";type Aspects=();type Relations=();}
/// worth_query_structured_value_binding!(Input for () { identity: "example.operation.input.v1" });
/// worth_query_operation!(Read for Schema, input Input; access { read_entities: [Record]; });
/// fn accepts_read<T: OperationReads<Read>>() {}
/// accepts_read::<Unlisted>();
/// ```
///
/// Generic schemas enforce the same unlisted-member boundary:
/// ```compile_fail,E0277
/// use worth_query_declaration::facade::application_schema::*;
/// use worth_query_declaration::{worth_query_operation, worth_query_structured_value_binding};
/// trait Bound: ApplicationSchema {}
/// struct Listed;
/// impl worth_query_declaration::facade::application_schema::fragment::Entity for Listed { type Placement = worth_query_declaration::facade::application_schema::fragment::Inherited;const NAME:&'static str="Listed";type Aspects=();type Relations=();}
/// struct Unlisted;
/// impl worth_query_declaration::facade::application_schema::fragment::Entity for Unlisted { type Placement = worth_query_declaration::facade::application_schema::fragment::Inherited;const NAME:&'static str="Unlisted";type Aspects=();type Relations=();}
/// worth_query_structured_value_binding!(Input for () { identity: "generic.access.input" });
/// worth_query_operation!(Read for S: Bound, input Input; access { read_entities: [Listed]; });
/// fn require<T: OperationReads<Read>>() {}
/// require::<Unlisted>();
/// ```
pub trait ApplicationDeclaredOperation<Schema>: ApplicationOperationMarkerIdentity<Schema> {
    fn declare_access(
        schema: ApplicationSchemaDeclarationBuilder<Schema>,
    ) -> ApplicationSchemaDeclarationBuilder<Schema>;
}

impl<Schema> ApplicationSchemaDeclarationBuilder<Schema> {
    /// Registers one operation with explicit effect/aftermath policy and its declared access.
    /// No read-work ceiling is inferred from the access set. Access registers first, so a
    /// body-derived read or program the access already declares is not repeated.
    pub fn declared_operation<Operation>(
        self,
        definition: ApplicationOperationDefinition<
            Schema,
            Operation,
            <Operation::InputBinding as ApplicationStructuredValueBinding>::Value,
        >,
    ) -> Self
    where
        Operation: ApplicationDeclaredOperation<Schema> + 'static,
        <Operation::InputBinding as ApplicationStructuredValueBinding>::Value: 'static,
    {
        Operation::declare_access(self).operation(definition)
    }

    /// Registers a body action, carrying an authoring refusal to schema finalization.
    pub fn declared_body_operation<Operation>(
        mut self,
        definition: impl Into<
            Result<
                ApplicationOperationDefinition<
                    Schema,
                    Operation,
                    <Operation::InputBinding as ApplicationStructuredValueBinding>::Value,
                >,
                super::ApplicationOperationBodyAuthoringDenial,
            >,
        >,
    ) -> Self
    where
        Operation: ApplicationDeclaredOperation<Schema> + 'static,
        <Operation::InputBinding as ApplicationStructuredValueBinding>::Value: 'static,
    {
        match definition.into() {
            Ok(definition) => self.declared_operation(definition),
            Err(cause) => {
                self.refusal.get_or_insert_with(|| {
                    super::ApplicationSchemaDeclarationDenial::InvalidOperationBody {
                        operation: Operation::IDENTIFIER.to_owned(),
                        cause,
                    }
                });
                self
            }
        }
    }

    /// Registers the access `project` appends as one set, the projection
    /// `worth_query_operation!` generates: a read, program or precondition that
    /// included fragments or inline clauses repeat registers once. Repeating a
    /// whole operation declaration still refuses as a duplicate member.
    #[doc(hidden)]
    pub fn operation_access_set(self, project: impl FnOnce(Self) -> Self) -> Self {
        let first = self.contribution_member_count();
        let first_record = self.member_provenance.fragments.access.len();
        let mut schema = project(self);
        schema.retain_first_operation_access_since(first);
        let records = &mut schema.member_provenance.fragments.access;
        let start = first_record.min(records.len());
        for record in records.split_off(start) {
            if !records[start..].contains(&record) {
                records.push(record);
            }
        }
        schema
    }
}

#[cfg(test)]
mod tests;
