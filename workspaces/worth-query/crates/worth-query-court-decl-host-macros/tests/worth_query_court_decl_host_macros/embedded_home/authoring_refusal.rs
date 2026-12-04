//! A fallible action expression refuses schema declaration with its original cause.
use worth_query_decl::facade::application_program::ApplicationFeatureDefinition;
use worth_query_decl::facade::application_schema::{
    ApplicationOperationBodyAuthoringDenial, ApplicationOperationMarkerIdentity as _,
    ApplicationSchemaDeclarationBuilder, ApplicationSchemaDeclarationDenial,
};
use worth_query_host::facade::worth_query_application_program;

use super::{NotebookSchema, Notes, RemoveBinding, RemoveOp, Removed};

worth_query_application_program! {
    feature RefusedNoteAction<NotebookSchema> for Notes => RefusedNoteRuntime {
        body_action(RemoveBinding, Removed) {
            operation: RemoveOp::reference().typed_body().finish_pure_definition();
        };
    }
}

#[test]
fn an_invalid_body_action_keeps_its_operation_and_authoring_denial() {
    let schema = ApplicationSchemaDeclarationBuilder::<NotebookSchema>::for_schema();
    let result = RefusedNoteAction::declare_members(schema).build();
    assert!(matches!(
        result,
        Err(ApplicationSchemaDeclarationDenial::InvalidOperationBody {
            operation, cause: ApplicationOperationBodyAuthoringDenial::Empty,
        }) if operation == RemoveOp::IDENTIFIER
    ));
}
