//! Real Host readers consume shared field grants; creation keeps its narrower scope.
use super::*;
use worth_query_declaration::facade::application_schema::fragment::select_field;
use worth_query_declaration::facade::application_schema::fragment::RecordSelection;
struct ContentReads;
struct KeyReads;
impl OperationReads<operation::Change> for ContentReads {}
impl OperationReads<created_content::Create> for KeyReads {}

pub(super) fn change(
    schema: ApplicationSchemaDeclarationBuilder<Schema>,
) -> ApplicationSchemaDeclarationBuilder<Schema> {
    let scope = ApplicationDecisionReadScopeDefinition::<Schema, ContentReads>::new()
        .field(select_field::<_, _, _, String, _, _>(
            ContentModel,
            Record,
            super::Identity,
            "Key",
        ))
        .field(select_field::<
            _,
            _,
            _,
            <Values as RecordSelection>::Value,
            _,
            _,
        >(ContentModel, Record, Samples, "Values"))
        .field(select_field::<
            _,
            _,
            _,
            <UnboundValues as RecordSelection>::Value,
            _,
            _,
        >(ContentModel, Record, Samples, "UnboundValues"))
        .field(select_field::<
            _,
            _,
            _,
            <OtherValues as RecordSelection>::Value,
            _,
            _,
        >(ContentModel, Record, OtherSamples, "OtherValues"))
        .field(select_field::<
            _,
            _,
            _,
            <VersionedValues as RecordSelection>::Value,
            _,
            _,
        >(
            ContentModel, Record, VersionedSamples, "VersionedValues"
        ));
    let reference = scope.reference().expect("fixed content scope");
    schema
        .decision_read_scope(scope)
        .operation_decision_read_scope(operation::Change::reference(), reference)
}

pub(super) fn create(
    schema: ApplicationSchemaDeclarationBuilder<Schema>,
) -> ApplicationSchemaDeclarationBuilder<Schema> {
    let scope =
        ApplicationDecisionReadScopeDefinition::<Schema, KeyReads>::new().field(select_field::<
            _,
            _,
            _,
            String,
            _,
            _,
        >(
            ContentModel,
            Record,
            super::Identity,
            "Key",
        ));
    let reference = scope.reference().expect("fixed key scope");
    schema
        .decision_read_scope(scope)
        .operation_decision_read_scope(created_content::Create::reference(), reference)
}
