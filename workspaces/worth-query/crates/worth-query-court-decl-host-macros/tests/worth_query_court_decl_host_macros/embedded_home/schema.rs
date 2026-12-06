//! The embedded notebook's records, identity, and action and read contracts.
use serde::{Deserialize, Serialize};
use worth_query_decl::facade::{
    application_identity::ApplicationIdentityNamespace, application_schema::fragment::*,
    authentication::*, worth_query_identity, worth_query_identity_namespace,
    worth_query_native_scalar_bindings, worth_query_principal_binding,
    worth_query_structured_value_binding, WorthQuery, WorthQueryAction, WorthQueryRecord,
    WorthQueryRelation, WorthQueryRow, WorthQuerySchema,
};
use worth_query_host::facade::primary_graph::{
    WorthQueryOperationBodyDecision, WorthQueryOperationBodyDenial,
};
use worth_query_host::facade::worth_query_actions;

use super::NotebookSchema;

pub const NOTEBOOK: ApplicationIdentityNamespace = worth_query_identity_namespace!("notebook.v1");

#[derive(Clone, Copy, WorthQuerySchema)]
#[worth_query(fragment, bindings = Codecs, members(Editor, Mapping, Note))]
pub struct Records;

worth_query_native_scalar_bindings!(pub Codecs);
impl Scalar<WorthQueryExternalPrincipalIdentity> for Codecs {
    type Binding = WorthQueryExternalPrincipalIdentityBinding;
    const WRITABLE: bool = false;
}
impl Scalar<WorthQueryPrincipalMappingStatus> for Codecs {
    type Binding = WorthQueryPrincipalMappingStatusBinding;
}

#[derive(Clone, Copy, WorthQuerySchema)]
#[worth_query(entity, aspects(EditorFacts), reference(NotebookSchema, Records))]
pub struct Editor;

#[derive(Clone, Copy, WorthQuerySchema)]
#[worth_query(
    entity,
    aspects(MappingFacts),
    relations(MappingEditor),
    reference(NotebookSchema, Records)
)]
pub struct Mapping;

#[derive(Clone, Copy, WorthQuerySchema)]
#[worth_query(entity, aspects(NoteFacts), reference(NotebookSchema, Records))]
pub struct Note;

#[derive(WorthQueryRelation)]
#[worth_query(from = Mapping, to = Editor, reference(NotebookSchema, Records))]
pub struct MappingEditor;

#[derive(WorthQueryRecord)]
#[worth_query(bindings = Codecs, aspect = EditorFacts, fragment = Records, entity = Editor)]
pub struct EditorRow {
    #[worth_query(equality, unique, read_only)]
    pub id: u64,
}

#[derive(WorthQueryRecord)]
#[worth_query(bindings = Codecs, aspect = MappingFacts, fragment = Records, entity = Mapping)]
pub struct MappingRow {
    #[worth_query(equality)]
    pub identity: WorthQueryExternalPrincipalIdentity,
    #[worth_query(equality)]
    pub status: WorthQueryPrincipalMappingStatus,
}

#[derive(WorthQueryRecord)]
#[worth_query(bindings = Codecs, aspect = NoteFacts, fragment = Records, entity = Note)]
pub struct NoteRow {
    #[worth_query(equality, unique, read_only)]
    pub id: u64,
    pub priority: u64,
    pub label: Option<String>,
    #[worth_query(read_only)]
    pub source: Option<u64>,
}

worth_query_structured_value_binding!(pub BodyDenial for WorthQueryOperationBodyDenial {
    identity: worth_query_identity!(NOTEBOOK, denial)
});

worth_query_principal_binding! {
    pub EditorBinding in NotebookSchema, mapping Mapping => Editor {
        identity: MappingRow::COL.identity,
        status: MappingRow::COL.status,
        target: MappingEditor,
        principal: EditorRow::COL.id,
    }
    context pub Desktop {
        idempotency: u64 = worth_query_identity!(NOTEBOOK, idempotency),
        denial: BodyDenial,
    }
}

#[derive(Clone, Debug, Deserialize, Serialize, WorthQueryAction)]
#[worth_query(
    schema = NotebookSchema, context = Desktop, namespace = NOTEBOOK, member,
    input = AddInput, operation = AddOp, binding = AddBinding, delivery = Added,
    body, program, reads(Editor), creates(Note)
)]
pub struct Add {
    #[worth_query(scope = EditorRow::COL.id)]
    pub editor: u64,
    pub id: u64,
    pub priority: u64,
}

#[derive(Clone, Debug, Deserialize, Serialize, WorthQueryAction)]
#[worth_query(
    schema = NotebookSchema, context = Desktop, namespace = NOTEBOOK, member,
    input = UpdateInput, operation = UpdateOp, binding = UpdateBinding, delivery = Updated,
    body, program, reads(Note)
)]
pub struct Update {
    #[worth_query(scope = NoteRow::COL.id)]
    pub id: u64,
    pub previous: u64,
    pub priority: u64,
}

#[derive(Clone, Debug, Deserialize, Serialize, WorthQueryAction)]
#[worth_query(
    schema = NotebookSchema, context = Desktop, namespace = NOTEBOOK, member,
    input = RemoveInput, operation = RemoveOp, binding = RemoveBinding, delivery = Removed,
    body, program, reads(Note), deletes(Note)
)]
pub struct Remove {
    #[worth_query(scope = NoteRow::COL.id)]
    pub id: u64,
}

pub const FIRST_NOTE: u64 = 11;
pub const SECOND_NOTE: u64 = 12;
type NoteDecision = WorthQueryOperationBodyDecision<NotebookSchema, Note>;

worth_query_actions! {
    schema = NotebookSchema, context = Desktop, namespace = NOTEBOOK, member, program,
    scope = NoteRow::COL.id, scope_const = FIRST_NOTE;

    #[derive(Clone, Debug, Deserialize, Serialize, WorthQueryAction)]
    #[worth_query(body, decision = NoteDecision, principal_only,
        access(read_fields: [NoteRow::COL.id]; writes: [NoteRow::COL.priority];))]
    pub struct PrioritizeFirst {
        pub priority: u64,
    }

    #[derive(Clone, Debug, Deserialize, Serialize, WorthQueryAction)]
    #[worth_query(body, decision = NoteDecision, principal_only, scope_const = SECOND_NOTE,
        access(read_fields: [NoteRow::COL.id]; writes: [NoteRow::COL.priority];))]
    pub struct PrioritizeSecond {
        pub priority: u64,
    }
}

#[derive(Clone, Debug, Eq, PartialEq, WorthQueryRow)]
#[worth_query(schema = NotebookSchema, root = Note, namespace = NOTEBOOK, member)]
pub struct NoteView {
    #[worth_query(field = NoteRow::COL.priority)]
    pub priority: u64,
    #[worth_query(field = NoteRow::COL.label)]
    pub label: Option<String>,
    #[worth_query(field = NoteRow::COL.source)]
    pub source: Option<u64>,
}

#[derive(Clone, Debug, WorthQuery)]
#[worth_query(
    schema = NotebookSchema, context = Desktop, namespace = NOTEBOOK, member,
    result = NoteView, public = true, root = Note, scope = NoteRow::COL.id, cardinality = ExactlyOne, limits = 1
)]
pub struct ReadNote {
    #[worth_query(scope)]
    pub id: u64,
}
