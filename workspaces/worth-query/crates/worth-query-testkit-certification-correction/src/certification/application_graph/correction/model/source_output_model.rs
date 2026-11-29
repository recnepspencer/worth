//! A generated authored output and a same-shaped decoy under real output roles.
use super::{
    edit::{DenialBinding, ResultBinding},
    schema::*,
};
use worth_query_decl::facade::application_schema::fragment::select_field;
use worth_query_decl::facade::worth_query_mutation_binding;
use worth_query_host::facade::{
    declaration::{application_operation::*, application_program::*, application_schema::*},
    primary_graph::*,
    *,
};

#[derive(Clone, Debug, worth_foundational::facade::WorthValue)]
pub struct Issue {
    pub key: String,
}
#[derive(Clone, Debug, worth_foundational::facade::WorthValue)]
pub struct Issued {
    pub key: String,
    pub decoy: String,
}
#[derive(Clone, Debug, worth_foundational::facade::WorthValue)]
pub struct Record {
    pub key: String,
    pub original_key: String,
    pub payload: u64,
}
#[derive(Clone, Debug, worth_foundational::facade::WorthValue)]
pub struct Recorded {
    pub original_key: String,
    pub payload: u64,
}
#[derive(Clone, Debug, worth_foundational::facade::WorthValue)]
pub struct Retire {
    pub key: String,
    pub output_key: String,
}
impl Issue {
    pub fn scope_key(input: &Self) -> String {
        input.key.clone()
    }
}
impl Record {
    pub fn scope_key(input: &Self) -> String {
        input.key.clone()
    }
}
impl Retire {
    pub fn scope_key(input: &Self) -> String {
        input.key.clone()
    }
}
worth_query_structured_value_binding!(pub IssueInput for Issue { identity: "source-output.issue.input.v1" });
worth_query_structured_value_binding!(pub IssueResult for Issued { identity: "source-output.issue.result.v1" });
worth_query_structured_value_binding!(pub RecordInput for Record { identity: "source-output.record.input.v1" });
worth_query_structured_value_binding!(pub RecordResult for Recorded { identity: "source-output.record.result.v1" });
worth_query_structured_value_binding!(pub RetireInput for Retire { identity: "source-output.retire.input.v1" });
worth_query_operation!(pub IssueOperation for NumericSchema, input IssueInput);
worth_query_operation!(pub RecordOperation for NumericSchema, input RecordInput);
worth_query_operation!(pub RetireOperation for NumericSchema, input RetireInput);

impl OperationCreates<IssueOperation> for Number {}

worth_query_operation_reads!(RetireOperation => [Number]);
impl OperationDeletes<RetireOperation> for Number {}

pub struct IssueDecision {
    pub target: WorthQueryInvariantMutationTarget<NumericSchema, Number>,
    pub serial: u64,
}
pub struct Outputs;
impl ApplicationMutationOutputContract<NumericSchema> for Outputs {
    const ROLES: &'static [ApplicationMutationOutputRoleDescriptor] =
        &[Actual::DESCRIPTOR, Decoy::DESCRIPTOR];
}
pub struct Actual;
pub struct Decoy;
#[macro_export]
macro_rules! worlds_certification_application_graph_correction_model_source_output_model_rs_role {
    ($Role:ident, $name:literal) => {
        impl WorthQueryApplicationOutputRole for $Role {
            type Schema = NumericSchema;
            type Contract = Outputs;
            type Entity = Number;
            type Action = WorthQueryCreateOutput;
            type Cardinality = WorthQueryExactlyOneOutput;
            const NAME: &'static str = $name;
        }
    };
}
pub use crate::worlds_certification_application_graph_correction_model_source_output_model_rs_role as role;
role!(Actual, "issued-record");
role!(Decoy, "decoy-record");
pub struct RetiredOutputs;
pub struct Retired;
impl ApplicationMutationOutputContract<NumericSchema> for RetiredOutputs {
    const ROLES: &'static [ApplicationMutationOutputRoleDescriptor] = &[Retired::DESCRIPTOR];
}
impl WorthQueryApplicationOutputRole for Retired {
    type Schema = NumericSchema;
    type Contract = RetiredOutputs;
    type Entity = Number;
    type Action = WorthQueryRetireOutput;
    type Cardinality = WorthQueryExactlyOneOutput;
    const NAME: &'static str = "retired-record";
}
#[macro_export]
macro_rules! worlds_certification_application_graph_correction_model_source_output_model_rs_binding {
    ($Binding:ident, $Input:ident, $Codec:ident, $Operation:ident, $Result:ident, $Decision:ty, $Output:ty, $id:literal) => {
        worth_query_mutation_binding!(
            pub $Binding for $Input, schema NumericSchema,
            identity $id, input $Codec, operation $Operation, result $Result,
            idempotency String, identity "source-output.command.v1",
            decision $Decision, denial DenialBinding,
            handler identity $id, outputs $Output,
            principal ActorBinding, mapping ExternalMapping, principal_entity Principal,
            principal_identity u64, identity_binding U64ApplicationValueBinding,
            scope Key,
            field select_field::<_, _, _, String, _, _>(NumericModel, Number, NumberFacts, "Key"), value $Input::scope_key,
        );
    }
}
pub use crate::worlds_certification_application_graph_correction_model_source_output_model_rs_binding as binding;
binding!(
    IssueBinding,
    Issue,
    IssueInput,
    IssueOperation,
    IssueResult,
    IssueDecision,
    Outputs,
    "source-output.issue.v1"
);
binding!(RecordBinding, Record, RecordInput, RecordOperation, RecordResult, WorthQueryInvariantMutationTarget<NumericSchema, Number>, NoApplicationMutationOutputs, "source-output.record.v1");
binding!(RetireBinding, Retire, RetireInput, RetireOperation, ResultBinding, WorthQueryInvariantMutationTarget<NumericSchema, Number>, RetiredOutputs, "source-output.retire.v1");

impl ApplicationDeclaredOperation<NumericSchema> for IssueOperation {
    fn declare_access(
        schema: ApplicationSchemaDeclarationBuilder<NumericSchema>,
    ) -> ApplicationSchemaDeclarationBuilder<NumericSchema> {
        schema
            .operation_read_field(
                Self::reference(),
                select_field::<_, _, _, String, _, _>(NumericModel, Number, NumberFacts, "Key"),
            )
            .operation_read_field(
                Self::reference(),
                select_field::<_, _, _, u64, _, _>(NumericModel, Number, NumberFacts, "Secondary"),
            )
            .operation_write(
                Self::reference(),
                select_field::<_, _, _, String, _, _>(NumericModel, Number, NumberFacts, "Key"),
            )
            .operation_write(
                Self::reference(),
                select_field::<_, _, _, Counter, _, _>(
                    NumericModel,
                    Number,
                    NumberFacts,
                    "Primary",
                ),
            )
            .operation_write(
                Self::reference(),
                select_field::<_, _, _, u64, _, _>(NumericModel, Number, NumberFacts, "Secondary"),
            )
            .operation_write(
                Self::reference(),
                select_field::<_, _, _, bool, _, _>(
                    NumericModel,
                    Number,
                    NumberFacts,
                    "ReadEnabled",
                ),
            )
            .operation_write(
                Self::reference(),
                select_field::<_, _, _, u64, _, _>(NumericModel, Number, NumberFacts, "Ceiling"),
            )
            .operation_write(
                Self::reference(),
                select_field::<_, _, _, u64, _, _>(NumericModel, Number, NumberFacts, "Calculated"),
            )
            .operation_create(Self::reference(), Number::reference())
    }
}
pub fn declare(
    schema: ApplicationSchemaDeclarationBuilder<NumericSchema>,
) -> ApplicationSchemaDeclarationBuilder<NumericSchema> {
    schema
        .operation(
            RecordOperation::reference()
                .definition()
                .no_external_effect()
                .no_aftermath()
                .finish(),
        )
        .operation_read_field(
            RecordOperation::reference(),
            select_field::<_, _, _, String, _, _>(NumericModel, Number, NumberFacts, "Key"),
        )
        .operation_read_field(
            RecordOperation::reference(),
            select_field::<_, _, _, Counter, _, _>(NumericModel, Number, NumberFacts, "Primary"),
        )
        .operation_write(
            RecordOperation::reference(),
            select_field::<_, _, _, Counter, _, _>(NumericModel, Number, NumberFacts, "Primary"),
        )
        .application_mutation_binding::<RecordBinding>()
        .operation(
            RetireOperation::reference()
                .definition()
                .no_external_effect()
                .no_aftermath()
                .finish(),
        )
        .operation_read_entity(RetireOperation::reference(), Number::reference())
        .operation_read_field(
            RetireOperation::reference(),
            select_field::<_, _, _, String, _, _>(NumericModel, Number, NumberFacts, "Key"),
        )
        .operation_read_field(
            RetireOperation::reference(),
            select_field::<_, _, _, Counter, _, _>(NumericModel, Number, NumberFacts, "Primary"),
        )
        .operation_read_field(
            RetireOperation::reference(),
            select_field::<_, _, _, u64, _, _>(NumericModel, Number, NumberFacts, "Secondary"),
        )
        .operation_read_field(
            RetireOperation::reference(),
            select_field::<_, _, _, bool, _, _>(NumericModel, Number, NumberFacts, "ReadEnabled"),
        )
        .operation_read_field(
            RetireOperation::reference(),
            select_field::<_, _, _, u64, _, _>(NumericModel, Number, NumberFacts, "Ceiling"),
        )
        .operation_read_field(
            RetireOperation::reference(),
            select_field::<_, _, _, u64, _, _>(NumericModel, Number, NumberFacts, "Calculated"),
        )
        .operation_delete(RetireOperation::reference(), Number::reference())
        .application_mutation_binding::<RetireBinding>()
}

pub struct Feature;
impl ApplicationFeature<NumericSchema> for Feature {
    type Inputs = ApplicationFeatureInputLeaf;
    const IDENTITY: &'static str = "source-output.feature.v1";
}
pub struct Completion;
#[macro_export]
macro_rules! worlds_certification_application_graph_correction_model_source_output_model_rs_delivery {
    ($B:ty, $id:literal) => {
        impl ApplicationActionDelivery<NumericSchema, $B> for Completion {
            type Mode = ApplicationSourceCompletion;
            const IDENTITY: &'static str = $id;
        }
    };
}
pub use crate::worlds_certification_application_graph_correction_model_source_output_model_rs_delivery as delivery;
delivery!(IssueBinding, "source-output.issue.completion.v1");
delivery!(RecordBinding, "source-output.record.completion.v1");
delivery!(RetireBinding, "source-output.retire.completion.v1");
pub fn feature() -> ApplicationFeatureSpec {
    ApplicationFeatureSpec::root::<NumericSchema, Feature>()
        .action::<IssueBinding, Completion>()
        .finish_action()
        .action::<RecordBinding, Completion>()
        .finish_action()
        .action::<RetireBinding, Completion>()
        .finish_action()
        .finish()
}
