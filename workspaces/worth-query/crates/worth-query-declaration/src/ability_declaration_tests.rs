#[path = "ability_declaration_tests/records.rs"]
mod storage_model;
use crate::facade::application_schema::{ApplicationSchemaMember, OperationRequiresAbility};
pub use storage_model::*;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TransferInput;
worth_query_portable_type!(TransferInput => "worth.query.test.transfer-input");
worth_query_structured_value_binding!(
    pub TransferInputBinding for TransferInput {
        identity: <TransferInput as crate::facade::portable_identity::WorthQueryPortableType>::PORTABLE_TYPE_NAME
    }
);

worth_query_operation!(
    pub TransferOperation for AbilitySchema,
    input TransferInputBinding
);
worth_query_ability!(pub SendMoney scoped_to Account, in AbilitySchema);
impl crate::facade::application_schema::OperationRequiresAbility<TransferOperation> for SendMoney {}

use crate::facade::application_schema::{
    fragment::{self, *},
    *,
};
#[derive(Clone, Copy)]
pub struct AbilitySchema;
impl Fragment for AbilitySchema {
    type Truth = crate::facade::application_schema::fragment::Branched;
    const NAME: &'static str = "AbilitySchema";
    type Bindings = NoBindings;
    type Members = (AbilityModel, Contracts);
}
impl ApplicationSchema for AbilitySchema {
    const OWNER: &'static str = "WORTH.tests.ability";
    const NAME: &'static str = <Self as Fragment>::NAME;
    const MAJOR: u32 = 1;
    const MINOR: u32 = 0;
    fn declaration(
    ) -> Result<ApplicationSchemaDeclaration<Self>, ApplicationSchemaDeclarationDenial> {
        fragment::declare(Self)
    }
}
impl AbilitySchema {
    pub fn declaration(
    ) -> Result<ApplicationSchemaDeclaration<Self>, ApplicationSchemaDeclarationDenial> {
        <Self as ApplicationSchema>::declaration()
    }
}
pub struct Contracts;
impl Registration<AbilitySchema> for Contracts {
    fn register(
        schema: ApplicationSchemaDeclarationBuilder<AbilitySchema>,
    ) -> Result<
        ApplicationSchemaDeclarationBuilder<AbilitySchema>,
        ApplicationSchemaDeclarationDenial,
    > {
        Ok(schema
            .operation(
                TransferOperation::reference()
                    .definition()
                    .no_external_effect()
                    .no_aftermath()
                    .finish(),
            )
            .ability(SendMoney::reference())
            .operation_requires_ability(TransferOperation::reference(), SendMoney::reference()))
    }
}

#[test]
fn typed_ability_and_operation_requirement_enter_canonical_schema_meaning() {
    let declaration = AbilitySchema::declaration().expect("ability schema must declare");
    assert!(declaration.erased().members().iter().any(|member| matches!(
        member,
        ApplicationSchemaMember::Ability {
            ability,
            scope_entity,
        } if ability == "SendMoney" && scope_entity == "Account"
    )));
    assert!(declaration.erased().members().iter().any(|member| matches!(
        member,
        ApplicationSchemaMember::OperationAbility {
            operation,
            ability,
            scope_entity,
        } if operation == "TransferOperation"
            && ability == "SendMoney"
            && scope_entity == "Account"
    )));
}

#[test]
fn operation_requirement_is_a_compile_time_relationship() {
    fn requires<Operation, Ability: OperationRequiresAbility<Operation>>() {}
    requires::<TransferOperation, SendMoney>();
}
